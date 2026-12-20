use crate::analyze::Analysis;
use crate::model::{Harness, Location, Session};
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, ErrorKind};
use std::path::Path;

pub fn string<'a>(value: &'a Value, field: &str) -> &'a str {
    value[field].as_str().unwrap_or_default()
}

pub fn items(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn text(value: &Value) -> String {
    if let Some(string) = value.as_str() {
        return string.to_owned();
    }
    items(value)
        .filter_map(|block| block["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn args(value: &Value) -> Value {
    value
        .as_str()
        .and_then(|string| serde_json::from_str(string).ok())
        .unwrap_or_else(|| value.clone())
}

fn reported_failure(value: &Value) -> bool {
    value["is_error"].as_bool() == Some(true)
        || value["success"].as_bool() == Some(false)
        || value["exit_code"].as_i64().is_some_and(|code| code != 0)
        || matches!(string(value, "status"), "failed" | "error" | "denied")
}

fn json_lines(path: &Path, mut handle: impl FnMut(Value, u64)) -> std::io::Result<u64> {
    let mut reader = BufReader::new(File::open(path)?);
    let mut buffer = Vec::new();
    let mut line = 0;
    let mut malformed = 0;
    loop {
        buffer.clear();
        if reader.read_until(b'\n', &mut buffer)? == 0 {
            break;
        }
        line += 1;
        if buffer.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        match serde_json::from_slice(&buffer) {
            Ok(value) => handle(value, line),
            // An active writer may append the rest of the last record on the next scan.
            Err(_) if buffer.ends_with(b"\n") => malformed += 1,
            Err(_) => break,
        }
    }
    Ok(malformed)
}

#[derive(PartialEq)]
pub enum JsonFormat {
    Claude,
    Codex,
    Grok,
}

pub fn transcript(path: &Path, harness: JsonFormat) -> Result<(Vec<Session>, u64)> {
    let mut analysis = Analysis::default();
    analysis.harness = Some(match harness {
        JsonFormat::Claude => Harness::Claude,
        JsonFormat::Codex => Harness::Codex,
        JsonFormat::Grok => Harness::Grok,
    });
    let mut session = if harness == JsonFormat::Grok {
        path.parent()
            .and_then(Path::file_name)
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    } else {
        path.file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    let mut model = String::new();
    let mut codex_state = CodexState::default();
    let mut grok_outcomes = HashMap::new();
    if harness == JsonFormat::Grok
        && let Some(cwd) = crate::attribution::grok_working_directory(path)
    {
        analysis.identify("", &cwd, "");
    }
    let mut malformed = 0;
    if harness == JsonFormat::Grok {
        let events = path.with_file_name("events.jsonl");
        let events_result = json_lines(&events, |row, line| match string(&row, "type") {
            "turn_ended" if matches!(string(&row, "outcome"), "error" | "failed") => {
                // Grok's turn_ended event records no message, so its cause is unknown.
                analysis.turn_failure(&Location::GrokEvent { line }, "");
            }
            "tool_completed" => {
                if let Some(id) = row["tool_call_id"].as_str() {
                    grok_outcomes.insert(
                        id.to_owned(),
                        GrokOutcome {
                            failed: row["outcome"] == "error",
                            elapsed_ms: row["duration_ms"].as_u64(),
                        },
                    );
                }
            }
            _ => {}
        });
        match events_result {
            Ok(skipped) => malformed = skipped,
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    malformed += json_lines(path, |row, line| {
        let location = Location::Line { line };
        match harness {
            JsonFormat::Claude => {
                if let Some(id) = row["sessionId"].as_str() {
                    session = id.to_owned();
                }
                claude(&mut analysis, &row, &location);
            }
            JsonFormat::Codex => {
                if row["type"] == "session_meta"
                    && let Some(id) = row["payload"]["id"].as_str()
                {
                    session = id.to_owned();
                }
                codex(&mut analysis, &mut model, &mut codex_state, &row, &location);
            }
            JsonFormat::Grok => grok(&mut analysis, &grok_outcomes, &row, &location),
        }
    })?;
    if harness == JsonFormat::Grok {
        let usage = path.with_file_name("usage.json");
        match std::fs::read(&usage) {
            Ok(contents) => match serde_json::from_slice::<Value>(&contents) {
                Ok(value) => {
                    for row in items(&value["turns"]) {
                        add_usage(
                            &mut analysis,
                            row,
                            "",
                            string(row, "primaryModelId"),
                            "inputTokens",
                            "cachedReadTokens",
                            &Location::GrokUsage {
                                turn: row["turnNumber"].as_u64().unwrap_or_default(),
                            },
                            false,
                        );
                    }
                }
                Err(_) => malformed += 1,
            },
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok((vec![analysis.finish(session)], malformed))
}

fn claude(analysis: &mut Analysis, row: &Value, location: &Location) {
    let message = &row["message"];
    analysis.identify(
        string(message, "model"),
        string(row, "cwd"),
        string(&row["git"], "repository_url"),
    );
    let content = &message["content"];
    match string(row, "type") {
        "user" => {
            let has_result = items(content).any(|block| block["type"] == "tool_result");
            if !has_result
                && row["isMeta"] != true
                && row["isCompactSummary"] != true
                && (content.is_string()
                    || items(content)
                        .any(|block| matches!(string(block, "type"), "text" | "image")))
            {
                analysis.user();
            }
            for block in items(content).filter(|block| block["type"] == "tool_result") {
                analysis.timed_result(
                    string(block, "tool_use_id"),
                    &text(&block["content"]),
                    reported_failure(block),
                    None,
                    block,
                );
            }
        }
        "assistant" => {
            for block in items(content).filter(|block| block["type"] == "tool_use") {
                analysis.call(
                    string(block, "id"),
                    string(block, "name"),
                    &block["input"],
                    location,
                );
            }
            add_usage(
                analysis,
                &message["usage"],
                string(message, "id"),
                string(message, "model"),
                "input_tokens",
                "cache_read_input_tokens",
                location,
                true,
            );
            if row["isApiErrorMessage"] == true {
                analysis.turn_failure(location, &text(content));
            }
        }
        _ => {}
    }
}

#[derive(Default)]
struct CodexState {
    started: HashMap<String, f64>,
    total: Option<Value>,
    modern: bool,
    // Commands that a classic function call already recorded this turn, so an event for the same run is not counted twice.
    recorded: HashMap<String, usize>,
    // When the latest code-mode command this turn ended, in Unix seconds.
    command_end: Option<f64>,
}

// Row times have millisecond precision, so a start this close to the last end is not an overlap.
const OVERLAP_SLACK_SECONDS: f64 = 0.002;

// Code mode runs commands inside one JavaScript tool call, so only these events show them.
fn command_execution(
    analysis: &mut Analysis,
    state: &mut CodexState,
    item: &Value,
    at: &str,
    location: &Location,
) {
    let Some([.., flag, script]) = item["command"].as_array().map(Vec::as_slice) else {
        return;
    };
    let Some(command) = script.as_str().map(str::trim).filter(|_| flag == "-lc") else {
        return;
    };
    if let Some(count) = state.recorded.get_mut(command)
        && *count > 0
    {
        *count -= 1;
        return;
    }
    // The row is written when the command ends, so its start is that time less the duration.
    let end = crate::dataflow::utc_seconds(at);
    let duration = item["duration"]["secs"].as_f64().map(|secs| {
        secs + item["duration"]["nanos"].as_f64().unwrap_or_default() / 1_000_000_000.0
    });
    let overlaps = match (end, duration, state.command_end) {
        (Some(end), Some(duration), Some(previous)) => {
            end - duration < previous - OVERLAP_SLACK_SECONDS
        }
        _ => false,
    };
    if let Some(end) = end {
        state.command_end = Some(state.command_end.map_or(end, |previous| previous.max(end)));
    }
    // The event's exit_code field carries the status, so the output goes to the rules as printed.
    let id = format!("command-execution:{location:?}");
    analysis.nested_call(
        &id,
        "exec_command",
        &json!({"cmd": command}),
        location,
        overlaps,
    );
    analysis.timed_result(
        &id,
        string(item, "aggregated_output"),
        reported_failure(item),
        None,
        item,
    );
}

fn codex(
    analysis: &mut Analysis,
    model: &mut String,
    state: &mut CodexState,
    row: &Value,
    location: &Location,
) {
    let payload = &row["payload"];
    match (string(row, "type"), string(payload, "type")) {
        ("session_meta", _) => analysis.identify(
            string(payload, "model"),
            string(payload, "cwd"),
            string(&payload["git"], "repository_url"),
        ),
        ("turn_context", _) => {
            let selected = string(payload, "model");
            if !selected.is_empty() {
                *model = selected.into();
            }
            analysis.identify(
                selected,
                string(payload, "cwd"),
                string(&payload["git"], "repository_url"),
            );
        }
        ("event_msg", "user_message" | "task_started") => analysis.begin_task(),
        ("event_msg", "task_complete" | "turn_aborted") => {
            analysis.end_task();
            state.started.clear();
            state.recorded.clear();
            state.command_end = None;
        }
        ("event_msg", "item_completed") if payload["item"]["type"] == "CommandExecution" => {
            command_execution(
                analysis,
                state,
                &payload["item"],
                string(row, "timestamp"),
                location,
            );
        }
        ("token_usage_record", _) => {
            state.modern = true;
            add_usage(
                analysis,
                &payload["usage"],
                string(payload, "response_id"),
                string(payload, "model"),
                "input_tokens",
                "cached_input_tokens",
                location,
                false,
            );
        }
        ("event_msg", "error")
            if !matches!(
                string(payload, "codex_error_info"),
                "stream_disconnected" | "stream_error"
            ) =>
        {
            // The event error variant is terminal. Stream reconnect notices use stream_error.
            analysis.turn_failure(location, string(payload, "message"));
        }
        ("event_msg", "token_count") if !state.modern => {
            let info = &payload["info"];
            let total = &info["total_token_usage"];
            if !total.is_null() && state.total.as_ref() == Some(total) {
                return;
            }
            if !total.is_null() {
                state.total = Some(total.clone());
            }
            add_usage(
                analysis,
                &info["last_token_usage"],
                "",
                model,
                "input_tokens",
                "cached_input_tokens",
                location,
                false,
            );
        }
        ("response_item", "function_call" | "custom_tool_call") => {
            let arguments = if payload["type"] == "custom_tool_call" {
                &payload["input"]
            } else {
                &payload["arguments"]
            };
            let id = string(payload, "call_id");
            if let Some(at) =
                payload["internal_chat_message_metadata_passthrough"]["create_time"].as_f64()
            {
                state.started.entry(id.into()).or_insert(at);
            }
            let arguments = args(arguments);
            // Only a shell call runs the command an event reports; another tool can take the same string.
            if payload["type"] == "function_call"
                && crate::analyze::shell_tool(string(payload, "name"))
                && let Some(command) = crate::analyze::command(&arguments)
            {
                *state.recorded.entry(command.trim().into()).or_default() += 1;
            }
            analysis.call(
                string(payload, "call_id"),
                string(payload, "name"),
                &arguments,
                location,
            );
        }
        ("response_item", "function_call_output" | "custom_tool_call_output") => {
            let output = &payload["output"];
            let message = if output.is_object() {
                &output["content"]
            } else {
                output
            };
            let message = text(message);
            let id = string(payload, "call_id");
            let start = state.started.remove(id);
            let recorded = crate::dataflow::codex_duration_ms(&message).or_else(|| {
                let end = payload["internal_chat_message_metadata_passthrough"]["create_time"]
                    .as_f64()?;
                crate::dataflow::duration_ms(end - start?)
            });
            analysis.timed_result(id, &message, reported_failure(output), recorded, output);
        }
        _ => {}
    }
}

#[derive(Default)]
struct GrokOutcome {
    failed: bool,
    elapsed_ms: Option<u64>,
}

fn grok(
    analysis: &mut Analysis,
    outcomes: &HashMap<String, GrokOutcome>,
    row: &Value,
    location: &Location,
) {
    analysis.identify(
        string(row, "model_id"),
        string(row, "cwd"),
        string(&row["git"], "repository_url"),
    );
    match string(row, "type") {
        "user" if row["synthetic_reason"].is_null() => analysis.user(),
        "assistant" => {
            for call in items(&row["tool_calls"]) {
                analysis.call(
                    string(call, "id"),
                    string(call, "name"),
                    &args(&call["arguments"]),
                    location,
                );
            }
        }
        "tool_result" => {
            let id = string(row, "tool_call_id");
            let outcome = outcomes.get(id);
            analysis.timed_result(
                id,
                &text(&row["content"]),
                outcome.is_some_and(|value| value.failed) || reported_failure(row),
                outcome.and_then(|value| value.elapsed_ms),
                row,
            );
        }
        _ => {}
    }
}

pub fn devin_message(analysis: &mut Analysis, row: &Value, location: &Location) {
    let metadata = &row["metadata"];
    analysis.identify(
        string(metadata, "generation_model"),
        string(metadata, "working_directory"),
        string(&metadata["git"], "repository_url"),
    );
    match string(row, "role") {
        "user" if metadata["is_user_input"] != false => analysis.user(),
        "assistant" => {
            for call in items(&row["tool_calls"]) {
                analysis.call(
                    string(call, "id"),
                    string(call, "name"),
                    &args(&call["arguments"]),
                    location,
                );
            }
            add_usage(
                analysis,
                &metadata["metrics"],
                string(row, "message_id"),
                string(metadata, "generation_model"),
                "input_tokens",
                "cache_read_tokens",
                location,
                false,
            );
        }
        "tool" => analysis.timed_result(
            string(row, "tool_call_id"),
            &text(&row["content"]),
            reported_failure(&metadata["extensions"]["chisel/tool_result_meta"]),
            None,
            &metadata["extensions"]["chisel/tool_result_meta"],
        ),
        _ => {}
    }
}

pub fn devin_export(path: &Path) -> Result<(Vec<Session>, u64)> {
    let root: Value = serde_json::from_reader(BufReader::new(File::open(path)?))?;
    let id = root["session_id"]
        .as_str()
        .context("missing Devin session ID")?;
    root["steps"].as_array().context("missing Devin steps")?;
    let mut analysis = Analysis::default();
    analysis.harness = Some(Harness::Devin);
    analysis.identify(
        string(&root["agent"], "model_name"),
        string(&root, "working_directory"),
        string(&root["git"], "repository_url"),
    );
    for (index, row) in items(&root["steps"]).enumerate() {
        let location = Location::DevinStep {
            step: row["step_id"].as_u64().unwrap_or(index as u64),
        };
        match string(row, "source") {
            "user" => analysis.user(),
            "agent" => {
                analysis.identify(
                    string(row, "model_name"),
                    string(row, "working_directory"),
                    string(&row["git"], "repository_url"),
                );
                for call in items(&row["tool_calls"]) {
                    analysis.call(
                        string(call, "tool_call_id"),
                        string(call, "function_name"),
                        &args(&call["arguments"]),
                        &location,
                    );
                }
                for result in items(&row["observation"]["results"]) {
                    analysis.timed_result(
                        string(result, "source_call_id"),
                        &text(&result["content"]),
                        reported_failure(result),
                        None,
                        result,
                    );
                }
                add_usage(
                    &mut analysis,
                    &row["metrics"],
                    "",
                    string(row, "model_name"),
                    "prompt_tokens",
                    "cached_tokens",
                    &location,
                    false,
                );
            }
            _ => {}
        }
    }
    Ok((vec![analysis.finish(id.into())], 0))
}

#[allow(
    clippy::too_many_arguments,
    reason = "Provider adapters pass their usage field conventions"
)]
fn add_usage(
    analysis: &mut Analysis,
    row: &Value,
    id: &str,
    model: &str,
    input_field: &str,
    cache_field: &str,
    location: &Location,
    exclusive: bool,
) {
    if let (Some(input), Some(cached)) = (row[input_field].as_u64(), row[cache_field].as_u64()) {
        let total = if exclusive {
            input.saturating_add(cached).saturating_add(
                row["cache_creation_input_tokens"]
                    .as_u64()
                    .unwrap_or_default(),
            )
        } else {
            input
        };
        analysis.usage(id, model, total, cached, location);
    }
}
