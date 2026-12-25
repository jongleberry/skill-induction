//! Reads the token usage each harness records, one request at a time.
use super::{Directory, Selection, SessionType, Tokens};
use crate::analyze::{code_review, escalation_requests, operation, temporary};
use crate::attribution::{checkout_repository, grok_working_directory, remote_name};
use crate::dataflow::utc_seconds;
use crate::json::{args, items, json_lines, string, text};
use crate::model::Harness;
use crate::scan::{Format, modified, stamps};
use crate::sqlite::{
    AgyError, AgyMetadata, Database, agy_models, agy_workspace, opened, read_only,
};
use anyhow::{Context, Result, bail};
use prost::Message;
use rayon::prelude::*;
use regex::Regex;
use serde_json::Value;
use std::collections::HashMap;
use std::io::{BufReader, ErrorKind};
use std::path::Path;
use std::sync::LazyLock;

// What a harness, its hooks or the user answer when they refuse a call, before any command output.
static DENIED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\A\s*(?:permission for this action was denied|permission to use |pretooluse:\w+ hook error|the user doesn.t want to proceed|this session is isolated in|tool call denied)|\baction was rejected\b|\bexec command rejected\b|\bapproval (?:denied|rejected)\b").unwrap()
});

pub struct Call {
    /// Copies of one response share its ID, within a transcript and across forked sessions.
    pub id: String,
    pub at: Option<f64>,
    pub model: String,
    /// Prompt size, when the record covers a single request.
    pub context: Option<u64>,
    pub tokens: Tokens,
}

pub struct Escalation {
    pub id: String,
    pub operation: String,
    pub denied: bool,
}

pub struct Transcript {
    pub session: String,
    pub harness: Harness,
    pub session_type: SessionType,
    pub directory: Directory,
    pub repository: Option<String>,
    /// The name of a deleted worktree's project directory, when nothing names its repository.
    pub worktree: Option<String>,
    pub calls: Vec<Call>,
    pub escalations: Vec<Escalation>,
    /// IDs of the compactions. None when the harness does not record them.
    pub compactions: Option<Vec<String>>,
    pub skipped_records: u64,
    // Whether a record's time was in the requested period, and whether one was before it.
    inside: bool,
    before: bool,
    // The last request each tool call made, by call ID.
    requests: HashMap<String, usize>,
}

// herdr keeps worktrees outside the checkout, in one directory per project.
fn herdr_project(cwd: &str) -> Option<String> {
    let name = cwd.split_once("/.herdr/worktrees/")?.1.split('/').next()?;
    Some(name.to_owned())
}

impl Transcript {
    fn new(path: &Path, harness: Harness) -> Self {
        Self {
            session: path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into(),
            harness,
            session_type: SessionType::Unknown,
            directory: Directory::Unknown,
            repository: None,
            worktree: None,
            calls: Vec::new(),
            escalations: Vec::new(),
            compactions: None,
            skipped_records: 0,
            inside: false,
            before: false,
            requests: HashMap::new(),
        }
    }

    fn locate(&mut self, cwd: &str, remote: &str) {
        if cwd.is_empty() || self.directory != Directory::Unknown {
            return;
        }
        self.directory = if code_review(cwd) {
            Directory::CodeReview
        } else if temporary(cwd) {
            Directory::Temporary
        } else {
            Directory::Project
        };
        self.repository = remote_name(remote).or_else(|| checkout_repository(Path::new(cwd)));
        if self.repository.is_none() {
            self.worktree = herdr_project(cwd);
        }
    }

    fn includes(&mut self, selection: &Selection, at: Option<f64>) -> bool {
        let included = selection.includes(at);
        self.inside |= included && at.is_some();
        self.before |= !included;
        included
    }

    /// Whether the whole session came before the period. A shared or touched store still lists it.
    pub fn outside(&self) -> bool {
        self.before && !self.inside && self.calls.is_empty()
    }

    // A transcript can repeat a call's line, so only its first copy counts.
    fn escalate(&mut self, id: &str, operations: Vec<String>) {
        if operations.is_empty() || self.requests.contains_key(id) {
            return;
        }
        for (n, operation) in operations.into_iter().enumerate() {
            self.escalations.push(Escalation {
                id: format!("{id}#{n}"),
                operation,
                denied: false,
            });
        }
        self.requests.insert(id.into(), self.escalations.len() - 1);
    }

    // A refusal ends a script, so it answers the script's last request.
    fn answer(&mut self, id: &str, output: &str) {
        if let Some(&index) = self.requests.get(id) {
            self.escalations[index].denied = DENIED.is_match(output);
        }
    }
}

fn count(row: &Value, field: &str) -> u64 {
    row[field].as_u64().unwrap_or_default()
}

fn seconds(row: &Value, field: &str) -> Option<f64> {
    utc_seconds(&string(row, field).replace("+00:00", "Z"))
}

pub fn read(path: &Path, format: Format, selection: &Selection) -> Result<Vec<Transcript>> {
    if !modified(&stamps(path, format)?, selection.since) {
        return Ok(Vec::new());
    }
    Ok(match format {
        Format::Claude => vec![claude(path, selection)?],
        Format::Codex => vec![codex(path, selection)?],
        Format::Grok => vec![grok(path, selection)?],
        Format::Agy => {
            vec![agy(path, selection).context("could not read Antigravity trajectory")?]
        }
        Format::AgyLegacy => {
            bail!("legacy Antigravity protobuf trajectory has no supported SQLite schema")
        }
        Format::Devin => devin(path, selection).context("could not read Devin session database")?,
        Format::DevinExport => {
            vec![devin_export(path, selection).context("could not read Devin export")?]
        }
    })
}

fn claude_tokens(usage: &Value) -> Tokens {
    let written = count(usage, "cache_creation_input_tokens");
    let split = &usage["cache_creation"];
    let cache_write_5m = count(split, "ephemeral_5m_input_tokens");
    let cache_write_1h = count(split, "ephemeral_1h_input_tokens");
    Tokens {
        calls: 1,
        uncached_input: count(usage, "input_tokens"),
        cache_write_5m,
        cache_write_1h,
        cache_write_unspecified: written.saturating_sub(cache_write_5m + cache_write_1h),
        cache_read: count(usage, "cache_read_input_tokens"),
        output: count(usage, "output_tokens"),
    }
}

fn claude(path: &Path, selection: &Selection) -> Result<Transcript> {
    let mut transcript = Transcript::new(path, Harness::Claude);
    let mut compactions = Vec::new();
    let mut responses = HashMap::new();
    let mut replies: Vec<Vec<Call>> = Vec::new();
    let nested = path
        .components()
        .any(|part| part.as_os_str() == "subagents");
    let skipped = json_lines(path, |row, _| {
        if transcript.session_type == SessionType::Unknown {
            transcript.session_type = match string(&row, "entrypoint") {
                _ if nested || row["isSidechain"] == true => SessionType::Subagent,
                "" => SessionType::Unknown,
                entry if entry.starts_with("sdk") => SessionType::Headless,
                _ => SessionType::Interactive,
            };
        }
        transcript.locate(string(&row, "cwd"), "");
        let at = seconds(&row, "timestamp");
        if !transcript.includes(selection, at) {
            return;
        }
        if row["subtype"] == "compact_boundary" {
            compactions.push(string(&row, "uuid").to_owned());
        }
        let message = &row["message"];
        for block in items(&message["content"]) {
            match string(block, "type") {
                "tool_use" if block["input"]["dangerouslyDisableSandbox"] == true => {
                    let label = operation(string(block, "name"), &block["input"]).0;
                    transcript.escalate(string(block, "id"), vec![label]);
                }
                "tool_result" if block["is_error"] == true => {
                    transcript.answer(string(block, "tool_use_id"), &text(&block["content"]));
                }
                _ => {}
            }
        }
        let usage = &message["usage"];
        let model = string(message, "model");
        // Claude Code writes its own notices as messages from a synthetic model.
        if row["type"] != "assistant" || !usage.is_object() || model == "<synthetic>" {
            return;
        }
        // One response can take several requests. Its own usage leaves out the advisor's, and its
        // cache-write split covers only some of its writes.
        let requests = match usage["iterations"].as_array() {
            Some(requests) if requests.len() > 1 => requests.as_slice(),
            _ => std::slice::from_ref(usage),
        };
        let id = string(message, "id");
        let calls: Vec<_> = requests
            .iter()
            .enumerate()
            .map(|(n, usage)| {
                let tokens = claude_tokens(usage);
                Call {
                    id: format!("{id}#{n}"),
                    at,
                    model: usage["model"].as_str().unwrap_or(model).into(),
                    context: Some(tokens.context()),
                    tokens,
                }
            })
            .collect();
        // Each content block of a response repeats its usage; the last line has the final count.
        let index = *responses.entry(id.to_owned()).or_insert(replies.len());
        if index < replies.len() {
            replies[index] = calls;
        } else {
            replies.push(calls);
        }
    })?;
    transcript.calls = replies.into_iter().flatten().collect();
    transcript.skipped_records = skipped;
    transcript.compactions = Some(compactions);
    Ok(transcript)
}

fn codex(path: &Path, selection: &Selection) -> Result<Transcript> {
    let mut transcript = Transcript::new(path, Harness::Codex);
    let mut compactions = Vec::new();
    let skipped = json_lines(path, |row, line| {
        let payload = &row["payload"];
        let kind = string(&row, "type");
        if kind == "session_meta" && transcript.session_type == SessionType::Unknown {
            let source = &payload["source"];
            transcript.session_type = match source.as_str() {
                Some("cli" | "vscode") => SessionType::Interactive,
                Some("exec") => SessionType::Headless,
                _ if source["subagent"]["other"] == "guardian" => SessionType::ApprovalReviewer,
                _ if !source["subagent"].is_null() => SessionType::Subagent,
                _ => SessionType::Unknown,
            };
            transcript.locate(
                string(payload, "cwd"),
                string(&payload["git"], "repository_url"),
            );
        }
        let at = seconds(&row, "timestamp");
        if !transcript.includes(selection, at) {
            return;
        }
        match (kind, string(payload, "type")) {
            ("compacted", _) => compactions.push(format!("{}:{line}", transcript.session)),
            ("token_usage_record", _) => {
                let usage = &payload["usage"];
                let input = count(usage, "input_tokens");
                let read = count(usage, "cached_input_tokens");
                let written = count(usage, "cache_write_input_tokens");
                transcript.calls.push(Call {
                    id: string(payload, "response_id").into(),
                    at,
                    model: string(payload, "model").into(),
                    context: Some(input),
                    tokens: Tokens {
                        calls: 1,
                        uncached_input: input.saturating_sub(read + written),
                        cache_write_unspecified: written,
                        cache_read: read,
                        output: count(usage, "output_tokens"),
                        ..Tokens::default()
                    },
                });
            }
            (_, "function_call" | "custom_tool_call") => {
                let id = string(payload, "call_id");
                let name = string(payload, "name");
                let arguments = args(if payload["type"] == "function_call" {
                    &payload["arguments"]
                } else {
                    &payload["input"]
                });
                if arguments["sandbox_permissions"] == "require_escalated" {
                    transcript.escalate(id, vec![operation(name, &arguments).0]);
                } else if name == "exec"
                    && let Some(script) = arguments.as_str()
                {
                    let labels = escalation_requests(script)
                        .into_iter()
                        .map(|request| request.label.unwrap_or_else(|| "exec".into()))
                        .collect();
                    transcript.escalate(id, labels);
                }
            }
            (_, "function_call_output" | "custom_tool_call_output") => {
                transcript.answer(string(payload, "call_id"), &text(&payload["output"]));
            }
            _ => {}
        }
    })?;
    transcript.skipped_records = skipped;
    transcript.compactions = Some(compactions);
    Ok(transcript)
}

fn sidecar(path: &Path, name: &str) -> Result<Value> {
    match std::fs::File::open(path.with_file_name(name)) {
        Ok(file) => Ok(serde_json::from_reader(BufReader::new(file))
            .with_context(|| format!("invalid {name}"))?),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Value::Null),
        Err(error) => Err(error.into()),
    }
}

// Grok records usage for each turn, not for each request.
fn grok(path: &Path, selection: &Selection) -> Result<Transcript> {
    let mut transcript = Transcript::new(path, Harness::Grok);
    transcript.session = path
        .parent()
        .and_then(Path::file_name)
        .unwrap_or_default()
        .to_string_lossy()
        .into();
    transcript.locate(&grok_working_directory(path).unwrap_or_default(), "");
    for turn in items(&sidecar(path, "usage.json")?["turns"]) {
        let at = seconds(turn, "endedAt");
        let calls = count(turn, "modelCalls");
        if !transcript.includes(selection, at) || calls == 0 {
            continue;
        }
        let input = count(turn, "inputTokens");
        let read = count(turn, "cachedReadTokens");
        let written = count(turn, "cacheCreationTokens");
        transcript.calls.push(Call {
            id: String::new(),
            at,
            model: string(turn, "primaryModelId").into(),
            context: (calls == 1).then_some(input),
            tokens: Tokens {
                calls,
                uncached_input: input.saturating_sub(read + written),
                cache_write_unspecified: written,
                cache_read: read,
                output: count(turn, "outputTokens"),
                ..Tokens::default()
            },
        });
    }
    // The count covers the whole session, so it can include compactions before the cutoff.
    if !transcript.calls.is_empty() {
        let total = count(&sidecar(path, "signals.json")?, "compactionCount");
        transcript.compactions = Some(vec![String::new(); total as usize]);
    }
    Ok(transcript)
}

fn agy(path: &Path, selection: &Selection) -> Result<Transcript> {
    let connection = read_only(path)?;
    let mut transcript = Transcript::new(path, Harness::Agy);
    transcript.locate(&agy_workspace(&connection)?, "");
    let models = agy_models(&connection)?;
    let mut query = connection.prepare(
        "SELECT metadata, error_details FROM steps
         WHERE step_format = 0 AND metadata IS NOT NULL ORDER BY idx",
    )?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        let Ok(metadata) = AgyMetadata::decode(row.get_ref(0)?.as_blob()?) else {
            transcript.skipped_records += 1;
            continue;
        };
        let at = metadata.created.map(|time| time.seconds as f64);
        if !transcript.includes(selection, at) {
            continue;
        }
        if let Some(usage) = metadata.usage
            && let Some(uncached_input) = usage.uncached_input
        {
            let tokens = Tokens {
                calls: 1,
                uncached_input,
                cache_read: usage.cached_input,
                output: usage.output,
                ..Tokens::default()
            };
            transcript.calls.push(Call {
                at,
                model: models.get(&usage.response_id).cloned().unwrap_or_default(),
                id: usage.response_id,
                context: Some(tokens.context()),
                tokens,
            });
        }
        if let Some(tool) = metadata.tool {
            let arguments = args(&Value::String(tool.arguments));
            if arguments["BypassSandbox"] == true {
                transcript.escalate(&tool.id, vec![operation(&tool.name, &arguments).0]);
                let error = row.get_ref(1)?.as_blob_or_null()?.unwrap_or_default();
                let error = AgyError::decode(error).unwrap_or_default().message;
                transcript.answer(&tool.id, &error);
            }
        }
    }
    Ok(transcript)
}

fn devin(path: &Path, selection: &Selection) -> Result<Vec<Transcript>> {
    let connection = read_only(path)?;
    let source = connection.source(path);
    let mut query = connection.prepare("SELECT id, working_directory FROM sessions ORDER BY id")?;
    let sessions = query
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .and_then(|rows| rows.collect::<rusqlite::Result<Vec<(String, String)>>>())?;
    sessions
        .into_par_iter()
        .map_init(
            || read_only(&source),
            |connection, (id, cwd)| devin_session(opened(connection)?, path, id, &cwd, selection),
        )
        .collect()
}

// Reads every branch, because an abandoned one was still paid for. Branches repeat the messages
// they share.
fn devin_session(
    connection: &Database,
    path: &Path,
    id: String,
    cwd: &str,
    selection: &Selection,
) -> Result<Transcript> {
    let mut transcript = Transcript::new(path, Harness::Devin);
    transcript.locate(cwd, "");
    // The query leaves out earlier messages.
    transcript.before = selection.since > 0;
    let mut query = connection.prepare_cached(
        "SELECT chat_message, created_at FROM message_nodes
         WHERE session_id = ?1 AND created_at >= ?2 ORDER BY node_id",
    )?;
    let mut rows = query.query(rusqlite::params![id, selection.since as i64])?;
    while let Some(row) = rows.next()? {
        transcript.inside = true;
        let Ok(message) = serde_json::from_str::<Value>(row.get_ref(0)?.as_str()?) else {
            transcript.skipped_records += 1;
            continue;
        };
        let metadata = &message["metadata"];
        let usage = &metadata["metrics"];
        if message["role"] != "assistant" || usage["input_tokens"].is_null() {
            continue;
        }
        let tokens = Tokens {
            calls: 1,
            // Devin's input count leaves out cache reads and writes.
            uncached_input: count(usage, "input_tokens"),
            cache_write_unspecified: count(usage, "cache_creation_tokens"),
            cache_read: count(usage, "cache_read_tokens"),
            output: count(usage, "output_tokens"),
            ..Tokens::default()
        };
        transcript.calls.push(Call {
            id: format!("{id}:{}", string(&message, "message_id")),
            at: Some(row.get::<_, i64>(1)? as f64),
            model: string(metadata, "generation_model").into(),
            context: Some(tokens.context()),
            tokens,
        });
    }
    transcript.session = id;
    Ok(transcript)
}

fn devin_export(path: &Path, selection: &Selection) -> Result<Transcript> {
    let root: Value = serde_json::from_reader(BufReader::new(std::fs::File::open(path)?))?;
    let mut transcript = Transcript::new(path, Harness::Devin);
    transcript.session = root["session_id"]
        .as_str()
        .context("missing Devin session ID")?
        .into();
    transcript.locate(string(&root, "working_directory"), "");
    for step in items(&root["steps"]) {
        let usage = &step["metrics"];
        let at = seconds(step, "timestamp");
        if !transcript.includes(selection, at) || usage["prompt_tokens"].is_null() {
            continue;
        }
        let input = count(usage, "prompt_tokens");
        let read = count(usage, "cached_tokens");
        transcript.calls.push(Call {
            id: String::new(),
            at,
            model: string(step, "model_name").into(),
            context: Some(input),
            tokens: Tokens {
                calls: 1,
                uncached_input: input.saturating_sub(read),
                cache_read: read,
                output: count(usage, "completion_tokens"),
                ..Tokens::default()
            },
        });
    }
    Ok(transcript)
}
