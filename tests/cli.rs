use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn run(args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_skill-induction"))
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn finding<'a>(report: &'a Value, kind: &str) -> &'a Value {
    report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["kind"] == kind)
        .unwrap_or(&Value::Null)
}

#[test]
fn connects_real_format_calls_to_results_and_reports_source_pointers() {
    let dir = tempfile::tempdir().unwrap();
    let agy = dir.path().join("trajectory.db");
    let devin = dir.path().join("sessions.db");
    for (file, sql) in [
        (&agy, include_str!("fixtures/conversations/agy.sql")),
        (&devin, include_str!("fixtures/transcripts/devin.sql")),
    ] {
        // The vendor does not expose a fixture factory. These rows model its read-only schema.
        rusqlite::Connection::open(file)
            .unwrap()
            .execute_batch(sql)
            .unwrap();
    }
    let claude = run(&[
        "--input",
        fixture("projects/claude.jsonl").to_str().unwrap(),
    ]);
    assert_eq!(claude["coverage"]["claude"]["turns"], 1);
    assert_eq!(
        finding(&claude, "missing_cli")["examples"][0]["location"]["line"],
        2
    );
    assert_eq!(finding(&claude, "retry")["attempts"], 1);
    assert_eq!(finding(&claude, "cycle")["attempts"], 2);
    assert_eq!(
        finding(&claude, "cache_miss")["uncached_input_tokens"],
        22400
    );
    assert!(!claude.to_string().contains("PRIVATE_FIXTURE_BODY"));

    let codex = run(&[
        "--input",
        fixture("sessions/rollout-codex.jsonl").to_str().unwrap(),
        "--all",
    ]);
    assert_eq!(codex["coverage"]["codex"]["turns"], 2);
    assert_eq!(codex["coverage"]["codex"]["usage_records"], 1);
    assert_eq!(
        finding(&codex, "sandbox")["activity"][1]["operation"],
        "git status"
    );
    assert_eq!(finding(&codex, "sandbox")["sessions"], 1);
    assert!(finding(&codex, "tool_failure").is_null());

    let grok = run(&["--input", fixture("grok").to_str().unwrap()]);
    assert_eq!(grok["coverage"]["grok"]["skipped_records"], 1);
    assert_eq!(grok["coverage"]["grok"]["turns"], 1);
    assert_eq!(
        finding(&grok, "turn_failure")["examples"][0]["location"]["kind"],
        "grok_event"
    );
    assert_eq!(
        finding(&grok, "bad_parameters")["operations"][0],
        "cargo check"
    );

    let agy = run(&[
        "--harness",
        "agy",
        "--input",
        agy.to_str().unwrap(),
        "--all",
    ]);
    assert_eq!(
        finding(&agy, "missing_input")["examples"][0]["location"]["step"],
        1
    );

    assert_eq!(agy["coverage"]["agy"]["skipped_records"], 3);
    assert_eq!(agy["coverage"]["agy"]["usage_records"], 1);
    assert_eq!(finding(&agy, "turn_failure")["occurrences"], 1);
    let native = run(&["--harness", "devin", "--input", devin.to_str().unwrap()]);
    assert_eq!(native["coverage"]["devin"]["skipped_records"], 1);
    assert_eq!(native["coverage"]["devin"]["calls"], 1);
    assert_eq!(
        finding(&native, "missing_cli")["examples"][0]["location"]["node"],
        3
    );

    let export = run(&[
        "--input",
        fixture("transcripts/export.json").to_str().unwrap(),
    ]);
    assert_eq!(
        finding(&export, "missing_cli")["examples"][0]["location"]["step"],
        7
    );
}

#[test]
fn checkpoint_handles_reuse_append_replacement_and_deleted_sources() {
    let dir = tempfile::tempdir().unwrap();
    let transcripts = dir.path().join("projects");
    fs::create_dir(&transcripts).unwrap();
    let path = transcripts.join("example.jsonl");
    let contents = fs::read(fixture("projects/claude.jsonl")).unwrap();
    fs::write(&path, &contents).unwrap();
    let state = dir.path().join("state.json");
    let input = ["--input", transcripts.to_str().unwrap()];
    let incremental = ["--input", input[1], "--state", state.to_str().unwrap()];
    let initial = run(&incremental);
    assert_eq!(initial, run(&incremental));
    assert!(
        !fs::read_to_string(&state)
            .unwrap()
            .contains("PRIVATE_FIXTURE_BODY")
    );

    let mut appended = contents;
    appended.extend_from_slice(br#"{"type":"assistant","isApiErrorMessage":true}"#);
    fs::write(&path, &appended).unwrap();
    let current = run(&incremental);
    assert_eq!(finding(&current, "turn_failure")["occurrences"], 1);
    assert_eq!(current, run(&input));

    let replacement = dir.path().join("replacement.jsonl");
    fs::write(
        &replacement,
        b"{\"type\":\"user\",\"message\":{\"content\":\"replacement\"}}\n",
    )
    .unwrap();
    fs::rename(replacement, &path).unwrap();
    let current = run(&incremental);
    assert_eq!(current["coverage"]["claude"]["turns"], 1);
    assert_eq!(current["findings"], serde_json::json!([]));
    fs::remove_file(path).unwrap();
    assert_eq!(run(&incremental)["coverage"], serde_json::json!({}));
}

#[test]
fn parallel_work_is_deterministic_and_workflows_need_cross_session_evidence() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["a.jsonl", "b.jsonl", "c.jsonl"] {
        fs::copy(fixture("projects/workflow.jsonl"), dir.path().join(name)).unwrap();
    }
    let input = [
        "--harness",
        "claude",
        "--input",
        dir.path().to_str().unwrap(),
        "--jobs",
    ];
    let serial = run(&[input.as_slice(), &["1"]].concat());
    let parallel = run(&[input.as_slice(), &["4"]].concat());
    assert_eq!(serial, parallel);
    assert_eq!(finding(&parallel, "repeated_workflow")["sessions"], 3);
    fs::remove_file(dir.path().join("a.jsonl")).unwrap();
    assert!(
        finding(
            &run(&[input.as_slice(), &["4"]].concat()),
            "repeated_workflow"
        )
        .is_null()
    );
}

#[test]
fn covers_live_and_older_json_forms_with_record_level_recovery() {
    let records = run(&[
        "--input",
        fixture("projects/records.jsonl").to_str().unwrap(),
        "--all",
    ]);
    assert_eq!(records["coverage"]["claude"]["skipped_records"], 1);
    assert_eq!(records["coverage"]["claude"]["calls"], 2);
    assert_eq!(records["coverage"]["claude"]["usage_records"], 1);
    assert_eq!(finding(&records, "sandbox")["occurrences"], 1);
    assert_eq!(finding(&records, "tool_failure")["occurrences"], 1);

    let legacy = run(&[
        "--harness",
        "codex",
        "--input",
        fixture("sessions/rollout-legacy.jsonl").to_str().unwrap(),
    ]);
    assert_eq!(legacy["coverage"]["codex"]["usage_records"], 1);
    assert_eq!(finding(&legacy, "turn_failure")["occurrences"], 1);
    assert_eq!(finding(&legacy, "bad_parameters")["operations"][0], "wait");

    let grok = run(&[
        "--harness",
        "grok",
        "--input",
        fixture("grok").to_str().unwrap(),
        "--all",
    ]);
    assert_eq!(
        finding(&grok, "cache_miss")["examples"][0]["location"],
        serde_json::json!({"kind":"grok_usage","turn":2})
    );
    let dir = tempfile::tempdir().unwrap();
    fs::copy(
        fixture("grok/chat_history.jsonl"),
        dir.path().join("chat_history.jsonl"),
    )
    .unwrap();
    let report = run(&["--input", dir.path().to_str().unwrap()]);
    assert_eq!(report["coverage"]["grok"]["usage_records"], 0);
    fs::write(dir.path().join("usage.json"), b"{").unwrap();
    let report = run(&["--input", dir.path().to_str().unwrap()]);
    assert_eq!(report["coverage"]["grok"]["skipped_records"], 1);
}

#[test]
fn automatic_discovery_honors_harness_selection_and_cutoff() {
    let dir = tempfile::tempdir().unwrap();
    let secondary = dir.path().join("codex-data");
    let archives = secondary.join("archived_sessions");
    fs::create_dir_all(&archives).unwrap();
    let file = archives.join("archived.jsonl");
    fs::copy(fixture("sessions/rollout-codex.jsonl"), &file).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_skill-induction"));
    command
        .env_remove("CLAUDE_CONFIG_DIR")
        .env_remove("XDG_DATA_HOME")
        .env("HOME", dir.path())
        .env("CODEX_HOME", &secondary);
    let output = command.output().unwrap();
    assert!(output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["coverage"]["codex"]["turns"], 2);

    let when = file
        .metadata()
        .unwrap()
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let output = command
        .args([
            "--harness",
            "codex",
            "--modified-since",
            &(when + 1).to_string(),
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["coverage"], serde_json::json!({}));
}

#[test]
fn incompatible_flags_and_bad_checkpoints_fail_without_touching_sources() {
    let executable = env!("CARGO_BIN_EXE_skill-induction");
    let dir = tempfile::tempdir().unwrap();
    let transcript = dir.path().join("rollout-sample.jsonl");
    fs::copy(fixture("sessions/rollout-codex.jsonl"), &transcript).unwrap();
    let transcript_path = transcript.to_str().unwrap();
    let state = dir.path().join("state.json");
    let state_path = state.to_str().unwrap();
    for extra in [
        vec!["--state", state_path, "--report", state_path],
        vec!["--report", transcript_path],
        vec!["--state", state_path],
        vec!["--report", "/"],
    ] {
        fs::write(&state, br#"{"version":0,"entries":{}}"#).unwrap();
        let output = Command::new(executable)
            .args(["--input", transcript_path])
            .args(extra)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        assert_eq!(
            fs::read(&transcript).unwrap(),
            fs::read(fixture("sessions/rollout-codex.jsonl")).unwrap()
        );
    }
    let output = Command::new(executable)
        .env_remove("HOME")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn report_files_and_unsupported_sources_are_distinct_from_empty_reports() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("legacy.pb");
    fs::write(&path, b"legacy trajectory").unwrap();
    let summary = dir.path().join("result/report.json");
    let output = Command::new(env!("CARGO_BIN_EXE_skill-induction"))
        .args([
            "--harness",
            "agy",
            "--input",
            path.to_str().unwrap(),
            "--host",
            "example",
            "--report",
            summary.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(output.stdout.is_empty());
    let report: Value = serde_json::from_reader(fs::File::open(summary).unwrap()).unwrap();
    assert_eq!(report["skipped_sources"], 1);
    assert_eq!(report["host"], "example");
    assert!(
        report["skipped_source_examples"][0][1]
            .as_str()
            .unwrap()
            .contains("legacy Antigravity")
    );
}

#[test]
fn deduplicates_a_native_devin_chain_and_its_export() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("sessions.db");
    let connection = rusqlite::Connection::open(&database).unwrap();
    connection
        .execute_batch(include_str!("fixtures/transcripts/devin.sql"))
        .unwrap();
    fs::copy(
        fixture("transcripts/duplicate.json"),
        dir.path().join("export.json"),
    )
    .unwrap();
    let report = run(&[
        "--harness",
        "devin",
        "--input",
        dir.path().to_str().unwrap(),
    ]);
    assert_eq!(report["coverage"]["devin"]["files"], 2);
    assert_eq!(report["coverage"]["devin"]["sessions"], 1);
    assert_eq!(report["coverage"]["devin"]["calls"], 1);
}

#[test]
fn ranks_sandbox_activities_and_counts_one_session_once() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["example-a.jsonl", "example-b.jsonl"] {
        fs::copy(fixture("projects/records.jsonl"), dir.path().join(name)).unwrap();
    }
    fs::copy(
        fixture("projects/empty.jsonl"),
        dir.path().join("empty.jsonl"),
    )
    .unwrap();
    let report = run(&[
        "--input",
        dir.path().to_str().unwrap(),
        "--harness",
        "claude",
    ]);
    assert_eq!(report["coverage"]["claude"]["files"], 3);
    assert_eq!(report["coverage"]["claude"]["sessions"], 2);
    assert_eq!(finding(&report, "sandbox")["sessions"], 2);
    assert_eq!(finding(&report, "sandbox")["activity"][0]["occurrences"], 2);
    assert_eq!(
        finding(&report, "sandbox")["activity"][0]["operation"],
        "gh"
    );
}

#[test]
fn distinguishes_missing_invalid_and_unreadable_explicit_inputs() {
    let dir = tempfile::tempdir().unwrap();
    let not_transcript = dir.path().join("input.txt");
    fs::write(&not_transcript, b"text").unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_skill-induction"));
    for path in [not_transcript.as_path(), &dir.path().join("missing.txt")] {
        let output = command
            .args(["--input", path.to_str().unwrap()])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        command = Command::new(env!("CARGO_BIN_EXE_skill-induction"));
    }

    #[cfg(unix)]
    {
        let output = command.args(["--input", "/dev/null"]).output().unwrap();
        assert_eq!(output.status.code(), Some(1));

        let state = dir.path().join("state-loop");
        std::os::unix::fs::symlink(&state, &state).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_skill-induction"))
            .args([
                "--input",
                dir.path().to_str().unwrap(),
                "--state",
                state.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
    }
}

#[test]
fn database_schema_errors_are_reported_as_skipped_sources() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("sessions.db");
    let connection = rusqlite::Connection::open(&database).unwrap();
    connection
        .execute_batch(
            "CREATE TABLE sessions(id TEXT, main_chain_id INTEGER);
         INSERT INTO sessions VALUES ('bad-head','text')",
        )
        .unwrap();
    let inputs = ["--harness", "devin", "--input", database.to_str().unwrap()];
    assert_eq!(run(&inputs)["skipped_sources"], 1);
    connection
        .execute("UPDATE sessions SET main_chain_id = 1", [])
        .unwrap();
    assert_eq!(run(&inputs)["skipped_sources"], 1);
}

#[test]
fn output_failures_are_visible_and_preserve_existing_paths() {
    let dir = tempfile::tempdir().unwrap();
    let binary = env!("CARGO_BIN_EXE_skill-induction");
    let input = dir.path().to_str().unwrap();
    let output = Command::new(binary)
        .args(["--input", input, "--report", input])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(dir.path().is_dir());
    #[cfg(unix)]
    {
        let output = Command::new(binary)
            .args(["--input", input, "--state", "/"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
    }

    let report = dir.path().join("report.json");
    let checkpoint = report.join("checkpoint.json");
    let output = Command::new(binary)
        .args([
            "--input",
            input,
            "--report",
            report.to_str().unwrap(),
            "--state",
            checkpoint.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(report.is_file());
}

#[test]
fn invalid_state_is_rejected_and_unsupported_transcripts_are_listed() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("checkpoint");
    fs::write(&state, b"malformed JSON").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_skill-induction"))
        .args([
            "--input",
            dir.path().to_str().unwrap(),
            "--state",
            state.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));

    // Each input exercises a different failed decode without affecting resolution of its siblings.
    for (name, source) in [
        ("broken.json", "{"),
        ("missing-id.json", "{\"steps\":[]}"),
        ("missing-steps.json", "{\"session_id\":\"example\"}"),
    ] {
        fs::write(dir.path().join(name), source).unwrap();
    }
    let report = run(&[
        "--input",
        dir.path().to_str().unwrap(),
        "--harness",
        "devin",
    ]);
    assert_eq!(report["skipped_sources"], 3);

    let db = dir.path().join("corrupt.db");
    fs::write(&db, b"not a database").unwrap();
    let report = run(&["--input", db.to_str().unwrap(), "--harness", "agy"]);
    assert_eq!(report["skipped_sources"], 1);
}

#[test]
fn grok_sidecar_io_errors_skip_the_source() {
    let dir = tempfile::tempdir().unwrap();
    fs::copy(
        fixture("grok/chat_history.jsonl"),
        dir.path().join("chat_history.jsonl"),
    )
    .unwrap();
    for sidecar in ["events.jsonl", "usage.json"] {
        let path = dir.path().join(sidecar);
        fs::create_dir(&path).unwrap();
        let result = run(&["--input", dir.path().to_str().unwrap()]);
        assert_eq!(result["skipped_sources"], 1);
        fs::remove_dir(path).unwrap();
    }
}

#[test]
fn unrecognized_tool_names_and_shell_expressions_have_generic_labels() {
    let summary = run(&[
        "--input",
        fixture("projects/odd-tools.jsonl").to_str().unwrap(),
    ]);
    let operations = summary["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["operations"][0].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(operations, ["shell", "unknown_tool"]);
}

#[test]
fn automatic_format_selection_recognizes_native_paths_and_skips_unrelated_files() {
    let dir = tempfile::tempdir().unwrap();
    let conversations = dir.path().join("conversations");
    let native = dir.path().join("devin/cli");
    fs::create_dir_all(&conversations).unwrap();
    fs::create_dir_all(&native).unwrap();
    for (db, sql) in [
        (
            conversations.join("example.db"),
            include_str!("fixtures/conversations/agy.sql"),
        ),
        (
            native.join("sessions.db"),
            include_str!("fixtures/transcripts/devin.sql"),
        ),
    ] {
        rusqlite::Connection::open(db)
            .unwrap()
            .execute_batch(sql)
            .unwrap();
    }
    fs::write(conversations.join("legacy.pb"), b"legacy").unwrap();
    fs::write(dir.path().join("notes"), b"unrelated").unwrap();
    let report = run(&["--input", dir.path().to_str().unwrap()]);
    assert_eq!(report["coverage"]["devin"]["sessions"], 1);
    assert_eq!(report["coverage"]["agy"]["sessions"], 1);
    assert_eq!(report["skipped_sources"], 1);
}

#[cfg(unix)]
#[test]
fn inaccessible_sidecar_metadata_does_not_reuse_a_checkpoint() {
    let dir = tempfile::tempdir().unwrap();
    fs::copy(
        fixture("grok/chat_history.jsonl"),
        dir.path().join("chat_history.jsonl"),
    )
    .unwrap();
    let state = dir.path().join("state");
    let args = [
        "--input",
        dir.path().to_str().unwrap(),
        "--state",
        state.to_str().unwrap(),
    ];
    assert_eq!(run(&args)["coverage"]["grok"]["sessions"], 1);
    let events = dir.path().join("events.jsonl");
    std::os::unix::fs::symlink(&events, &events).unwrap();
    let result = run(&args);
    assert_eq!(result["skipped_sources"], 1);
    assert!(result["coverage"]["grok"].is_null());
}

#[cfg(unix)]
#[test]
fn transcript_read_permission_errors_are_reported_as_skipped_sources() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rollout-private.jsonl");
    fs::copy(fixture("sessions/rollout-codex.jsonl"), &path).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
    let report = run(&["--input", path.to_str().unwrap()]);
    // Root or elevated capabilities can still read the fixture. Match the
    // filesystem's actual read permissions in both execution environments.
    if fs::File::open(&path).is_err() {
        assert_eq!(report["skipped_sources"], 1);
    } else {
        assert_eq!(report["coverage"]["codex"]["turns"], 2);
    }
}

#[test]
fn transcript_that_starts_mid_task_recovers_an_implicit_turn() {
    let path = fixture("sessions/rollout-partial-history.jsonl");
    let report = run(&["--input", path.to_str().unwrap()]);
    assert_eq!(report["coverage"]["codex"]["turns"], 1);
    assert_eq!(
        finding(&report, "missing_cli")["operations"][0],
        "cargo test"
    );
}

fn workflows(report: &Value) -> Vec<&Value> {
    report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|finding| finding["kind"] == "repeated_workflow")
        .collect()
}

#[test]
fn workflow_closure_uses_transcript_support_instead_of_occurrence_count() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["a.jsonl", "b.jsonl", "c.jsonl"] {
        fs::copy(
            fixture("projects/workflow-overlap.jsonl"),
            dir.path().join(name),
        )
        .unwrap();
    }
    let state = dir.path().join("workflow.checkpoint");
    let args = [
        "--harness",
        "claude",
        "--input",
        dir.path().to_str().unwrap(),
        "--all",
        "--state",
        state.to_str().unwrap(),
    ];
    let report = run(&args);
    let found = workflows(&report);
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0]["operations"],
        serde_json::json!(["Inspect", "Fetch", "Check", "Inspect", "Fetch"])
    );
    assert_eq!(found[0]["sessions"], 3);
    assert_eq!(found[0]["occurrences"], 3);
    assert_eq!(found[0]["examples"][0]["location"]["line"], 2);

    fs::copy(
        fixture("projects/workflow-extended.jsonl"),
        dir.path().join("b.jsonl"),
    )
    .unwrap();
    fs::copy(
        fixture("projects/workflow-short.jsonl"),
        dir.path().join("c.jsonl"),
    )
    .unwrap();
    let report = run(&args);
    let found = workflows(&report);
    assert_eq!(found.len(), 3);
    let short = found
        .iter()
        .find(|finding| finding["operations"] == serde_json::json!(["Inspect", "Fetch"]))
        .unwrap();
    assert_eq!(short["sessions"], 3);
    assert_eq!(short["occurrences"], 4);
    assert_eq!(report, run(&args));
    let extended = found
        .iter()
        .find(|finding| finding["operations"] == serde_json::json!(["Inspect", "Fetch", "Check"]))
        .unwrap();
    assert_eq!(extended["sessions"], 2);
}

#[test]
fn workflow_mining_finds_closed_windows_inside_long_turns() {
    let report = run(&[
        "--input",
        fixture("projects/workflow-long.jsonl").to_str().unwrap(),
        "--all",
    ]);
    let found = workflows(&report);
    assert_eq!(found.len(), 9);
    assert!(
        found
            .iter()
            .all(|finding| finding["operations"].as_array().unwrap().len() == 6)
    );
    assert!(found.iter().any(|finding| finding["operations"]
        == serde_json::json!([
            "Step_08", "Step_09", "Step_10", "Step_11", "Step_12", "Step_13"
        ])
        && finding["examples"][0]["location"]["line"] == 18));
}

#[test]
fn workflow_mining_preserves_turn_and_tool_boundaries() {
    let report = run(&[
        "--input",
        fixture("projects/workflow-boundaries.jsonl")
            .to_str()
            .unwrap(),
        "--all",
    ]);
    let found = workflows(&report);
    assert_eq!(found.len(), 2);
    assert_eq!(
        found[0]["operations"],
        serde_json::json!(["Before", "Prepare"])
    );
    assert_eq!(
        found[1]["operations"],
        serde_json::json!(["Finish", "Verify"])
    );
    assert_eq!(found[1]["examples"][0]["location"]["line"], 8);
}

#[test]
fn workflow_mining_respects_antigravity_planner_batches() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("trajectory.db");
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch(include_str!("fixtures/conversations/workflows.sql"))
        .unwrap();
    let report = run(&[
        "--input",
        path.to_str().unwrap(),
        "--harness",
        "agy",
        "--all",
    ]);
    let found = workflows(&report);
    assert_eq!(report["coverage"]["agy"]["calls"], 6);
    assert_eq!(found.len(), 2);
    assert_eq!(
        found[0]["operations"],
        serde_json::json!(["Before", "Prepare"])
    );
    assert_eq!(found[0]["examples"][0]["location"]["step"], 2);
    assert_eq!(
        found[1]["operations"],
        serde_json::json!(["Finish", "Verify"])
    );
}

#[test]
fn default_report_gives_closed_chains_with_the_same_operations_one_slot() {
    let dir = tempfile::tempdir().unwrap();
    for (fixture_name, copies) in [
        ("workflow-overlap", 3),
        ("workflow-extended", 3),
        ("workflow-short", 1),
    ] {
        for index in 0..copies {
            fs::copy(
                fixture(&format!("projects/{fixture_name}.jsonl")),
                dir.path().join(format!("{fixture_name}-{index}.jsonl")),
            )
            .unwrap();
        }
    }
    let args = [
        "--harness",
        "claude",
        "--input",
        dir.path().to_str().unwrap(),
    ];
    let default = run(&args);
    let found = workflows(&default);
    assert_eq!(found.len(), 2);
    assert_eq!(
        found[0]["operations"],
        serde_json::json!(["Inspect", "Fetch"])
    );
    assert_eq!(
        found[1]["operations"],
        serde_json::json!(["Inspect", "Fetch", "Check"])
    );
    let all = run(&[args.as_slice(), &["--all"]].concat());
    assert_eq!(all["matched_patterns"], default["matched_patterns"]);
    assert_eq!(workflows(&all).len(), 3);
}

#[test]
fn mines_bounded_same_resource_episodes_and_explicit_handle_dependencies() {
    let report = run(&[
        "--input",
        fixture("sessions/rollout-analysis.jsonl").to_str().unwrap(),
        "--all",
    ]);
    let dependency = finding(&report, "tool_dependency");
    assert_eq!(
        dependency["operations"],
        serde_json::json!(["exec", "wait"])
    );
    assert_eq!(dependency["occurrences"], 3);
    assert_eq!(dependency["examples"][0]["location"]["line"], 6);
    assert_eq!(dependency["examples"][0]["related_location"]["line"], 2);

    let gap = finding(&report, "gapped_workflow");
    assert_eq!(gap["operations"], serde_json::json!(["exec", "wait"]));
    assert_eq!(gap["occurrences"], 1);
    assert_eq!(gap["examples"][0]["location"]["line"], 2);
    assert!(!report.to_string().contains("synthetic-private-handle"));
}

#[test]
fn ranks_near_retries_using_observed_recovery_and_only_flags_known_read_pairs() {
    let dir = tempfile::tempdir().unwrap();
    for filename in ["rollout-a.jsonl", "rollout-b.jsonl", "rollout-c.jsonl"] {
        fs::copy(
            fixture("sessions/rollout-analysis.jsonl"),
            dir.path().join(filename),
        )
        .unwrap();
    }
    let report = run(&["--input", dir.path().to_str().unwrap()]);
    let near = finding(&report, "near_retry");
    assert_eq!(near["operations"], serde_json::json!(["wait"]));
    assert_eq!(near["attempts"], 3);
    assert_eq!(
        near["recovery"],
        serde_json::json!({
            "median_attempts":1, "recovered":3, "timed_calls":3, "observed_ms":4500
        })
    );
    assert!(finding(&report, "retry").is_null());
    assert!(
        near["score"].as_u64().unwrap()
            > finding(&report, "gapped_workflow")["score"]
                .as_u64()
                .unwrap()
    );

    let candidate = finding(&report, "parallel_candidate");
    assert_eq!(candidate["operations"], serde_json::json!(["Read", "Read"]));
    assert_eq!(candidate["occurrences"], 3);
    assert_eq!(candidate["examples"][0]["location"]["line"], 18);
    assert_eq!(candidate["examples"][0]["related_location"]["line"], 20);
    assert!(!report.to_string().contains("private-a.txt"));
}

#[test]
fn distinguishes_terminal_sessions_from_cell_ids_and_matches_explicit_boards() {
    let report = run(&[
        "--input",
        fixture("sessions/rollout-dataflow-edges.jsonl")
            .to_str()
            .unwrap(),
        "--all",
    ]);
    let edge = finding(&report, "tool_dependency");
    assert_eq!(
        edge["operations"],
        serde_json::json!(["cargo test", "write_stdin"])
    );
    assert_eq!(edge["examples"][0]["location"]["line"], 6);
    assert_eq!(edge["occurrences"], 1);
    let gaps = report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["kind"] == "gapped_workflow")
        .collect::<Vec<_>>();
    assert_eq!(gaps.len(), 2);
    assert_eq!(
        gaps[0]["operations"],
        serde_json::json!(["cargo test", "write_stdin"])
    );
    assert_eq!(
        gaps[1]["operations"],
        serde_json::json!(["read_board", "swarm_wait"])
    );
    assert_eq!(gaps[1]["occurrences"], 1);
    assert!(!report.to_string().contains("synthetic-board"));
}

#[test]
fn near_retries_that_fail_again_keep_their_observed_outcome() {
    let report = run(&[
        "--input",
        fixture("sessions/rollout-near-failures.jsonl")
            .to_str()
            .unwrap(),
        "--all",
    ]);
    let near = finding(&report, "near_retry");
    assert_eq!(near["occurrences"], 1);
    assert_eq!(near["recovery"]["recovered"], 0);
    assert_eq!(near["recovery"]["timed_calls"], 0);
}

#[test]
fn timing_covers_the_retry_attempt_instead_of_the_original_failure() {
    let source = fixture("grok-timed");
    let report = run(&["--input", source.to_str().unwrap()]);
    let retry = finding(&report, "retry");
    assert_eq!(retry["operations"], serde_json::json!(["git status"]));
    assert_eq!(retry["occurrences"], 1);
    assert_eq!(
        retry["recovery"],
        serde_json::json!({
            "median_attempts": 1,
            "recovered": 1,
            "timed_calls": 1,
            "observed_ms": 215
        })
    );
}

#[test]
fn finding_attribution_counts_models_by_harness_and_requires_complete_repo_evidence() {
    let codex = fixture("sessions/rollout-attribution.jsonl");
    let claude = fixture("projects/claude.jsonl");
    let args = ["--input", codex.to_str().unwrap()];
    let report = run(&args);
    let found = finding(&report, "missing_cli");
    assert_eq!(found["repository"], "github.com/example/attribution");
    assert_eq!(found["repository_count"], 1);
    assert_eq!(
        found["models_by_harness"]["codex"]["models"],
        serde_json::json!({"model-a":1,"model-b":1})
    );
    assert_eq!(found["examples"][0]["model"], "model-a");
    assert_eq!(found["examples"][0]["harness"], "codex");
    assert!(!report.to_string().contains("example-private-token"));

    let combined = run(&[args.as_slice(), &["--input", claude.to_str().unwrap()]].concat());
    let found = finding(&combined, "missing_cli");
    assert!(found["repository"].is_null());
    assert_eq!(found["repository_count"], 1);
    assert_eq!(found["repository_unknown_occurrences"], 1);
    assert_eq!(found["models_by_harness"]["claude"]["models"]["test"], 1);
}

#[test]
fn repository_attribution_resolves_checkouts_and_distinguishes_multiple_repositories() {
    let dir = tempfile::tempdir().unwrap();
    let checkout = dir.path().join("checkout");
    fs::create_dir_all(checkout.join(".git")).unwrap();
    fs::write(
        checkout.join(".git/config"),
        "[remote \"origin\"]\n url = git@github.com:Example/Other.git\n",
    )
    .unwrap();
    let file = dir.path().join("rollout-cwd.jsonl");
    let original = fs::read_to_string(fixture("sessions/rollout-attribution.jsonl")).unwrap();
    let mut writer = fs::File::create(&file).unwrap();
    use std::io::Write;
    for line in original.lines() {
        let mut row: Value = serde_json::from_str(line).unwrap();
        if matches!(row["type"].as_str(), Some("session_meta" | "turn_context")) {
            let obj = row["payload"].as_object_mut().unwrap();
            obj.remove("git");
            obj.insert("cwd".into(), serde_json::json!(checkout));
        }
        writeln!(writer, "{row}").unwrap();
    }
    drop(writer);
    let state = dir.path().join("state");
    let args = [
        "--input",
        file.to_str().unwrap(),
        "--state",
        state.to_str().unwrap(),
    ];
    let report = run(&args);
    assert_eq!(report, run(&args));
    assert_eq!(
        finding(&report, "missing_cli")["repository"],
        "github.com/example/other"
    );

    let original = fixture("sessions/rollout-attribution.jsonl");
    let report = run(&[args.as_slice(), &["--input", original.to_str().unwrap()]].concat());
    let found = finding(&report, "missing_cli");
    assert_eq!(found["repository_count"], 2);
    assert_eq!(found["repository_unknown_occurrences"], 0);
    assert!(found["repository"].is_null());
}

#[test]
fn grok_uses_the_working_directory_recorded_in_its_session_path() {
    let dir = tempfile::tempdir().unwrap();
    let checkout = dir.path().join("checkout");
    fs::create_dir_all(checkout.join(".git")).unwrap();
    fs::write(
        checkout.join(".git/config"),
        "[remote \"origin\"]\n url = https://github.com/example/grok\n",
    )
    .unwrap();
    let project = dir
        .path()
        .join("sessions")
        .join(checkout.to_str().unwrap().replace('/', "%2F"))
        .join("session");
    fs::create_dir_all(&project).unwrap();
    for name in ["chat_history.jsonl", "events.jsonl"] {
        fs::copy(fixture(&format!("grok-timed/{name}")), project.join(name)).unwrap();
    }
    let report = run(&["--input", project.to_str().unwrap()]);
    let retry = finding(&report, "retry");
    assert_eq!(retry["repository"], "github.com/example/grok");
    assert_eq!(retry["models_by_harness"]["grok"]["unknown_occurrences"], 1);
}

#[test]
fn devin_uses_its_native_session_working_directory_when_available() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sessions.db");
    let git = dir.path().join(".git");
    fs::create_dir(&git).unwrap();
    fs::write(
        git.join("config"),
        "[remote \"origin\"]\n url = https://github.com/example/devin\n",
    )
    .unwrap();
    let connection = rusqlite::Connection::open(&path).unwrap();
    connection
        .execute_batch(include_str!("fixtures/transcripts/devin.sql"))
        .unwrap();
    connection
        .execute("ALTER TABLE sessions ADD COLUMN working_directory TEXT", [])
        .unwrap();
    connection
        .execute(
            "UPDATE sessions SET working_directory = ?1",
            [dir.path().to_str().unwrap()],
        )
        .unwrap();
    let args = ["--input", path.to_str().unwrap(), "--harness", "devin"];
    assert_eq!(
        finding(&run(&args), "missing_cli")["repository"],
        "github.com/example/devin"
    );
    connection.execute("DROP TABLE sessions", []).unwrap();
    assert_eq!(run(&args)["skipped_sources"], 1);
}

#[test]
fn corrupt_devin_database_cannot_supply_repository_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sessions.db");
    fs::write(&path, b"not a database").unwrap();
    let report = run(&["--input", path.to_str().unwrap(), "--harness", "devin"]);
    assert_eq!(report["skipped_sources"], 1);
    assert_eq!(report["findings"], serde_json::json!([]));
}

#[test]
fn temporary_sessions_are_counted_and_can_be_left_out() {
    let dir = tempfile::tempdir().unwrap();
    for (name, cwd) in [
        ("eval-a", "/tmp/eval-a"),
        ("eval-b", "/tmp/eval-b"),
        ("work", "/home/dev/app"),
        ("review", "/tmp/code-reviewer-run-a1/tree"),
    ] {
        let rows = [
            serde_json::json!({"type": "user", "cwd": cwd, "message": {"content": "check"}}),
            serde_json::json!({"type": "assistant", "cwd": cwd, "isApiErrorMessage": true,
                "message": {"content": [{"type": "text", "text": "You've hit your 5-hour limit"}]}}),
        ];
        let text: Vec<_> = rows.iter().map(Value::to_string).collect();
        fs::write(dir.path().join(format!("{name}.jsonl")), text.join("\n")).unwrap();
    }
    let input = dir.path().to_str().unwrap();
    let report = run(&["--input", input, "--harness", "claude"]);
    let stop = finding(&report, "harness_stop");
    assert_eq!(
        (
            stop["sessions"].as_u64(),
            stop["temporary_sessions"].as_u64(),
            stop["code_review_sessions"].as_u64()
        ),
        (Some(4), Some(2), Some(1))
    );
    assert!(finding(&report, "turn_failure").is_null());

    let report = run(&[
        "--input",
        input,
        "--harness",
        "claude",
        "--exclude-temporary",
    ]);
    let stop = finding(&report, "harness_stop");
    assert_eq!(stop["sessions"], 2);
    assert_eq!(stop["code_review_sessions"], 1);
    assert!(stop.get("temporary_sessions").is_none());

    let report = run(&[
        "--input",
        input,
        "--harness",
        "claude",
        "--exclude",
        "eval-",
    ]);
    assert_eq!(report["coverage"]["claude"]["files"], 2);

    // An excluded transcript is still protected from being overwritten by the report.
    let excluded = dir.path().join("eval-a.jsonl");
    let before = fs::read(&excluded).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_skill-induction"))
        .args([
            "--input",
            input,
            "--harness",
            "claude",
            "--exclude",
            "eval-a",
        ])
        .args(["--report", excluded.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(fs::read(&excluded).unwrap(), before);
}

#[test]
fn a_checkpoint_from_before_code_mode_commands_names_its_version() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state.json");
    let input = fixture("projects/claude.jsonl");
    let args = [
        "--input",
        input.to_str().unwrap(),
        "--harness",
        "claude",
        "--state",
        state.to_str().unwrap(),
    ];
    run(&args);
    let text = fs::read_to_string(&state).unwrap();
    let old = text.replace("\"version\":9", "\"version\":8");
    assert_ne!(old, text);
    fs::write(&state, old).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_skill-induction"))
        .args(args)
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("unsupported checkpoint version 8; use a fresh --state path")
    );
}

#[test]
fn tags_retries_with_an_exit_code_stored_only_as_a_field() {
    let report = run(&[
        "--input",
        fixture("projects/structured-exit.jsonl").to_str().unwrap(),
    ]);
    assert_eq!(
        finding(&report, "retry")["operations"],
        serde_json::json!(["pr-shepherd", "exit 12"])
    );
}

#[test]
fn undecodable_antigravity_payloads_count_as_skipped_in_every_scan_mode() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("trajectory.db");
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute_batch(include_str!("fixtures/conversations/agy.sql"))
        .unwrap();
    // Without the corrupt status 3 payload the fixture skips only its format 8 and bad metadata
    // rows; the corrupt payload next to an error message is not counted.
    let skipped = |report: &Value| report["coverage"]["agy"]["skipped_records"].clone();
    let base = ["--harness", "agy", "--all", "--input", db.to_str().unwrap()];
    assert_eq!(skipped(&run(&base)), 3);

    let rules = dir.path().join("rules");
    fs::write(
        &rules,
        serde_json::json!({
            "version":1,
            "normalize":{"wrappers":[],"wrappers_with_value":[],"wrapper_prefixes":[]},
            "shell":{"skip_exit_codes":[],"skip_error_patterns":[],"skip_if_any_part":[],"skip_if_last_part":[],"journal":[]},
            "mcp":{"skip_servers":[],"skip_error_patterns":[]},
            "cases":[]
        })
        .to_string(),
    )
    .unwrap();
    let classified = run(&[&base[..], &["--classifier", rules.to_str().unwrap()]].concat());
    assert_eq!(skipped(&classified), 3);

    let state = dir.path().join("state");
    let checkpointed = [&base[..], &["--state", state.to_str().unwrap()]].concat();
    assert_eq!(skipped(&run(&checkpointed)), 3);
    assert_eq!(skipped(&run(&checkpointed)), 3);
    assert!(
        fs::read_to_string(&state)
            .unwrap()
            .contains("\"skipped_records\":3")
    );
}

#[test]
fn code_mode_commands_are_sequential_and_a_failed_one_can_recover() {
    let source = fixture("sessions/rollout-code-mode-retry.jsonl");
    let report = run(&["--input", source.to_str().unwrap()]);
    let retry = finding(&report, "retry");
    assert_eq!(
        retry["operations"],
        serde_json::json!(["git status", "exit 128"])
    );
    assert_eq!(retry["recovery"]["recovered"], 1);
}

#[test]
fn overlapping_code_mode_commands_are_not_a_retry() {
    let source = fixture("sessions/rollout-code-mode-retry-concurrent.jsonl");
    let report = run(&["--input", source.to_str().unwrap()]);
    // The same two commands logged one after the other are a retry; see the sequential fixture.
    assert!(finding(&report, "retry").is_null());
    assert_eq!(report["coverage"]["codex"]["calls"], 3);
}

#[test]
fn overlapping_code_mode_commands_do_not_form_a_workflow() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["rollout-a.jsonl", "rollout-b.jsonl", "rollout-c.jsonl"] {
        fs::copy(
            fixture("sessions/rollout-code-mode-chain-concurrent.jsonl"),
            dir.path().join(name),
        )
        .unwrap();
    }
    let report = run(&[
        "--harness",
        "codex",
        "--input",
        dir.path().to_str().unwrap(),
    ]);
    assert_eq!(report["coverage"]["codex"]["calls"], 9);
    assert!(
        workflows(&report)
            .iter()
            .all(|chain| chain["operations"] != serde_json::json!(["git status", "git diff"]))
    );
}

#[test]
fn a_code_mode_wrapper_is_not_a_step_in_repeated_workflows() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["rollout-a.jsonl", "rollout-b.jsonl", "rollout-c.jsonl"] {
        fs::copy(
            fixture("sessions/rollout-code-mode-chain.jsonl"),
            dir.path().join(name),
        )
        .unwrap();
    }
    let report = run(&[
        "--harness",
        "codex",
        "--input",
        dir.path().to_str().unwrap(),
    ]);
    let chains = workflows(&report);
    assert!(
        chains
            .iter()
            .any(|chain| chain["operations"] == serde_json::json!(["git status", "git diff"]))
    );
    assert!(
        report["findings"]
            .as_array()
            .unwrap()
            .iter()
            .all(|finding| !finding["operations"]
                .as_array()
                .unwrap()
                .iter()
                .any(|operation| operation == "exec"))
    );
}

#[test]
fn a_session_line_printed_by_a_code_mode_command_is_not_a_receipt() {
    let call = |id: &str, name: &str, args: Value| serde_json::json!({"type":"response_item","payload":{"type":"function_call","name":name,"call_id":id,"arguments":args.to_string()}});
    let result = |id: &str, output: &str| serde_json::json!({"type":"response_item","payload":{"type":"function_call_output","call_id":id,"output":output}});
    let rows = [
        serde_json::json!({"type":"session_meta","payload":{"id":"synthetic-printed-receipt"}}),
        serde_json::json!({"type":"event_msg","payload":{"type":"task_started"}}),
        serde_json::json!({"type":"event_msg","payload":{"type":"item_completed","item":{
            "type":"CommandExecution","command":["/bin/zsh","-lc","cat notes.txt"],"status":"completed",
            "aggregated_output":"Process running with session ID 7\n","exit_code":0,
            "duration":{"secs":1,"nanos":0}}}}),
        call("poll-7", "write_stdin", serde_json::json!({"session_id":7})),
        result("poll-7", "Process exited with code 0\nOutput:\n"),
        call(
            "start-8",
            "exec_command",
            serde_json::json!({"cmd":"cargo test"}),
        ),
        result("start-8", "Process running with session ID 8\n"),
        call("poll-8", "write_stdin", serde_json::json!({"session_id":8})),
        result("poll-8", "Process exited with code 0\nOutput:\n"),
        serde_json::json!({"type":"event_msg","payload":{"type":"task_complete"}}),
    ];
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rollout-printed-receipt.jsonl");
    fs::write(
        &path,
        rows.iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\n"),
    )
    .unwrap();
    let report = run(&["--input", path.to_str().unwrap(), "--all"]);
    let dependencies = report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["kind"] == "tool_dependency")
        .map(|item| item["operations"].clone())
        .collect::<Vec<_>>();
    // The classic start's receipt still links its poll; the printed line links nothing.
    assert_eq!(
        dependencies,
        [serde_json::json!(["cargo test", "write_stdin"])]
    );
}

#[test]
fn a_checkpoint_from_another_analyzer_version_reparses_every_source() {
    let dir = tempfile::tempdir().unwrap();
    let transcripts = dir.path().join("projects");
    fs::create_dir(&transcripts).unwrap();
    for name in ["one.jsonl", "two.jsonl"] {
        fs::copy(fixture("projects/claude.jsonl"), transcripts.join(name)).unwrap();
    }
    let state = dir.path().join("state.json");
    let args = [
        "--input",
        transcripts.to_str().unwrap(),
        "--harness",
        "claude",
        "--state",
        state.to_str().unwrap(),
    ];
    let honest = run(&args);
    assert_eq!(honest["coverage"]["claude"]["turns"], 2);

    // Mark each cached summary so reuse and reparsing give different turn counts.
    let text = fs::read_to_string(&state).unwrap();
    let marked = text.replace("\"turns\":1,", "\"turns\":50,");
    assert_ne!(marked, text);
    fs::write(&state, &marked).unwrap();
    assert_eq!(run(&args)["coverage"]["claude"]["turns"], 100);

    // A checkpoint from a different analyzer version, or from before the field, is not reused.
    // The version is whatever the binary writes, so a bump does not need this test edited.
    let version = serde_json::from_str::<Value>(&text).unwrap()["analyzer_version"]
        .as_u64()
        .unwrap();
    assert!(version > 0);
    let field = format!("\"analyzer_version\":{version},");
    let other = marked.replace(&field, "\"analyzer_version\":0,");
    assert_ne!(other, marked);
    let without = marked.replace(&field, "");
    assert_ne!(without, marked);
    for old in [other, without] {
        fs::write(&state, old).unwrap();
        assert_eq!(run(&args), honest);
        assert!(fs::read_to_string(&state).unwrap().contains(&field));
    }
}

// A Codex rollout of one turn: a code-mode script, the commands it logged before its reply, the
// reply, and the commands it logged after.
fn code_mode_rollout(
    dir: &Path,
    name: &str,
    script: &str,
    before: &[Value],
    reply: &str,
    after: &[Value],
) {
    let mut rows = vec![
        serde_json::json!({"type":"session_meta","payload":{"id":name}}),
        serde_json::json!({"type":"event_msg","payload":{"type":"task_started"}}),
        serde_json::json!({"type":"response_item","payload":{"type":"custom_tool_call","name":"exec","call_id":"m","input":script}}),
    ];
    rows.extend(before.iter().cloned());
    rows.push(serde_json::json!({"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"m","output":reply}}));
    rows.extend(after.iter().cloned());
    rows.push(serde_json::json!({"type":"event_msg","payload":{"type":"task_complete"}}));
    let text = rows.iter().map(Value::to_string).collect::<Vec<_>>();
    fs::write(dir.join(format!("{name}.jsonl")), text.join("\n")).unwrap();
}

// A command code mode logged: it ran from `start` to `end`, in seconds after 08:31:00.
fn code_mode_command(command: &str, start: f64, end: f64) -> Value {
    let at = format!("2026-12-12T08:31:{:06.3}Z", end);
    let duration = end - start;
    serde_json::json!({"timestamp":at,"type":"event_msg","payload":{"type":"item_completed","item":{
        "type":"CommandExecution","command":["/bin/zsh","-lc",command],"status":"completed",
        "exit_code":0,"aggregated_output":"ok",
        "duration":{"secs":duration.trunc(),"nanos":(duration.fract() * 1e9).round()}}}})
}

#[test]
fn code_mode_requests_to_leave_the_sandbox_are_counted() {
    let dir = tempfile::tempdir().unwrap();
    // One request names its command, one builds it at run time and logs nothing, and the last
    // command stays in the sandbox.
    let script = r#"await tools.exec_command({cmd: "git fetch origin", sandbox_permissions: "require_escalated", justification: "refresh"});
for (const c of commands) await tools.exec_command({cmd: c, sandbox_permissions: 'require_escalated'});
await tools.exec_command({cmd: 'git status'});"#;
    code_mode_rollout(
        dir.path(),
        "rollout-escalation",
        script,
        &[
            code_mode_command("git fetch origin", 0.0, 1.0),
            code_mode_command("git status", 1.5, 2.0),
        ],
        "Script completed",
        &[],
    );
    let report = run(&[
        "--input",
        dir.path().to_str().unwrap(),
        "--harness",
        "codex",
        "--all",
    ]);
    let mut activity = finding(&report, "sandbox")["activity"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| (item["operation"].clone(), item["occurrences"].clone()))
        .collect::<Vec<_>>();
    activity.sort_by_key(|(operation, _)| operation.to_string());
    assert_eq!(
        activity,
        [
            (serde_json::json!("exec"), serde_json::json!(1)),
            (serde_json::json!("git fetch"), serde_json::json!(1)),
        ]
    );
}

#[test]
fn claude_requests_to_leave_the_sandbox_are_counted() {
    let input = fixture("usage/claude/main.jsonl");
    let args = ["--harness", "claude", "--all", "--input"];
    let report = run(&[&args[..], &[input.to_str().unwrap()]].concat());
    let activity = &finding(&report, "sandbox")["activity"];
    assert_eq!(activity[0]["operation"], "git push");
    assert_eq!(activity[0]["occurrences"], 2);
}

#[test]
fn a_devin_cache_miss_counts_the_tokens_written_to_the_cache() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sessions.db");
    let connection = rusqlite::Connection::open(&path).unwrap();
    // The second prompt is as large as the first only when its cache writes count.
    connection
        .execute_batch(include_str!("fixtures/transcripts/devin-cache.sql"))
        .unwrap();
    let args = ["--harness", "devin", "--all", "--input"];
    let report = run(&[&args[..], &[path.to_str().unwrap()]].concat());
    assert_eq!(
        finding(&report, "cache_miss")["uncached_input_tokens"],
        30100
    );
}

#[test]
fn an_antigravity_finding_names_its_model_and_repository() {
    let dir = tempfile::tempdir().unwrap();
    let checkout = dir.path().join("app");
    fs::create_dir_all(checkout.join(".git")).unwrap();
    fs::write(
        checkout.join(".git/config"),
        "[remote \"origin\"]\n url = https://github.com/example/agy\n",
    )
    .unwrap();
    let path = dir.path().join("t.db");
    let connection = rusqlite::Connection::open(&path).unwrap();
    connection
        .execute_batch(include_str!("fixtures/usage/agy.sql"))
        .unwrap();
    // Protobuf field 1.1 is the workspace. Each length is one byte.
    let uri = format!("file://{}", checkout.to_str().unwrap());
    assert!(uri.len() < 126);
    let mut data = vec![10, uri.len() as u8 + 2, 10, uri.len() as u8];
    data.extend(uri.as_bytes());
    connection
        .execute("UPDATE trajectory_metadata_blob SET data = ?1", [data])
        .unwrap();
    let args = ["--harness", "agy", "--all", "--input"];
    let report = run(&[&args[..], &[path.to_str().unwrap()]].concat());
    let sandbox = finding(&report, "sandbox");
    assert_eq!(sandbox["repository"], "github.com/example/agy");
    assert_eq!(
        sandbox["models_by_harness"]["agy"]["models"]["gemini-example"],
        2
    );
}

#[test]
fn a_code_mode_script_that_returns_before_its_commands_is_still_their_wrapper() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["rollout-a", "rollout-b", "rollout-c"] {
        code_mode_rollout(
            dir.path(),
            name,
            "await tools.exec_command({cmd: 'git status'}); await tools.exec_command({cmd: 'git diff'});",
            &[],
            "Script running with cell ID g1:1\nWall time 1.0 seconds\nOutput:\n",
            &[
                code_mode_command("git status", 0.0, 1.0),
                code_mode_command("git diff", 1.5, 2.0),
            ],
        );
    }
    let report = run(&[
        "--input",
        dir.path().to_str().unwrap(),
        "--harness",
        "codex",
    ]);
    let chains = workflows(&report);
    assert!(
        chains
            .iter()
            .any(|chain| chain["operations"] == serde_json::json!(["git status", "git diff"]))
    );
    // The script and its commands are one action, so the script is not a step of its own.
    assert!(chains.iter().all(|chain| {
        !chain["operations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|operation| operation == "exec")
    }));
}

#[test]
fn a_long_code_mode_command_marks_every_command_it_overlaps_as_parallel() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["rollout-a", "rollout-b", "rollout-c"] {
        // `cargo test` runs from 1s to 4s, so it overlaps `git diff` as well as `ls`, though `ls`
        // started after `git diff` ended.
        code_mode_rollout(
            dir.path(),
            name,
            "await Promise.all(['git status', 'git diff', 'ls', 'cargo test'].map(cmd => tools.exec_command({cmd})));",
            &[
                code_mode_command("git status", 0.0, 0.5),
                code_mode_command("git diff", 0.6, 2.0),
                code_mode_command("ls", 2.5, 3.0),
                code_mode_command("cargo test", 1.0, 4.0),
            ],
            "Script completed",
            &[],
        );
    }
    let report = run(&[
        "--input",
        dir.path().to_str().unwrap(),
        "--harness",
        "codex",
    ]);
    assert_eq!(report["coverage"]["codex"]["calls"], 15);
    // `git diff` ran alongside `cargo test`, so it does not follow `git status` as a step.
    assert!(
        workflows(&report)
            .iter()
            .all(|chain| chain["operations"] != serde_json::json!(["git status", "git diff"]))
    );
}

// Three copies of one Codex turn, so a repeated chain in it is a repeated workflow.
fn repeated_codex_turn(dir: &Path, rows: &[Value]) {
    let mut text =
        vec![serde_json::json!({"type":"event_msg","payload":{"type":"task_started"}}).to_string()];
    text.extend(rows.iter().map(Value::to_string));
    text.push(
        serde_json::json!({"type":"event_msg","payload":{"type":"task_complete"}}).to_string(),
    );
    for name in ["a", "b", "c"] {
        let meta = serde_json::json!({"type":"session_meta","payload":{"id":name}}).to_string();
        let body = [vec![meta], text.clone()].concat().join("\n");
        fs::write(dir.join(format!("rollout-{name}.jsonl")), body).unwrap();
    }
}

fn script(id: &str, source: &str) -> Value {
    serde_json::json!({"type":"response_item","payload":{"type":"custom_tool_call","name":"exec","call_id":id,"input":source}})
}

fn reply(id: &str, output: &str) -> Value {
    serde_json::json!({"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":id,"output":output}})
}

fn chains(dir: &Path) -> Vec<Value> {
    let report = run(&["--input", dir.to_str().unwrap(), "--harness", "codex"]);
    workflows(&report)
        .into_iter()
        .map(|chain| chain["operations"].clone())
        .collect()
}

#[test]
fn polling_a_running_code_mode_script_is_part_of_the_script() {
    let dir = tempfile::tempdir().unwrap();
    repeated_codex_turn(
        dir.path(),
        &[
            script("one", "await tools.view_image({path: 'plan.png'});"),
            reply(
                "one",
                "Script running with cell ID g1:1\nWall time 10.0 seconds\nOutput:\n",
            ),
            serde_json::json!({"type":"response_item","payload":{"type":"function_call","name":"wait","call_id":"poll","arguments":"{\"cell_id\":\"g1:1\"}"}}),
            serde_json::json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"poll","output":"Script completed\nOutput:\n"}}),
            script("two", "await tools.exec_command({cmd: 'git status'});"),
            code_mode_command("git status", 1.0, 2.0),
            reply("two", "Script completed"),
        ],
    );
    let chains = chains(dir.path());
    // The script that ran no command is still a step; its poll is not.
    assert!(chains.contains(&serde_json::json!(["view_image", "git status"])));
    assert!(
        chains
            .iter()
            .all(|chain| !chain.to_string().contains("wait"))
    );
    // The poll still depends on the cell its script returned.
    let report = run(&[
        "--input",
        dir.path().to_str().unwrap(),
        "--harness",
        "codex",
    ]);
    assert_eq!(
        finding(&report, "tool_dependency")["operations"],
        serde_json::json!(["view_image", "wait"])
    );
}

#[test]
fn commands_a_script_runs_through_a_helper_belong_to_it() {
    let dir = tempfile::tempdir().unwrap();
    // The script calls a stored helper, so its source never names `exec_command`, and the
    // commands are logged after it returns.
    repeated_codex_turn(
        dir.path(),
        &[
            script(
                "one",
                "const run = eval(load('run')); await run('git status'); await run('git diff');",
            ),
            reply("one", "Script completed"),
            code_mode_command("git status", 0.0, 1.0),
            code_mode_command("git diff", 1.5, 2.0),
        ],
    );
    let chains = chains(dir.path());
    assert!(chains.contains(&serde_json::json!(["git status", "git diff"])));
    assert!(
        chains
            .iter()
            .all(|chain| !chain.to_string().contains("exec"))
    );
}

#[test]
fn a_script_that_runs_no_command_is_a_step_of_its_own() {
    let dir = tempfile::tempdir().unwrap();
    // The first script names `exec_command` but takes the branch that does not call it.
    repeated_codex_turn(
        dir.path(),
        &[
            script(
                "one",
                "if (done) text('ok'); else await tools.exec_command({cmd: 'make'});",
            ),
            reply("one", "Script completed"),
            script("two", "await tools.exec_command({cmd: 'git status'});"),
            code_mode_command("git status", 1.0, 2.0),
            reply("two", "Script completed"),
        ],
    );
    assert!(chains(dir.path()).contains(&serde_json::json!(["exec", "git status"])));
}

#[test]
fn a_script_that_calls_one_tool_is_labeled_with_that_tool() {
    let dir = tempfile::tempdir().unwrap();
    repeated_codex_turn(
        dir.path(),
        &[
            script(
                "poll",
                "text(await tools.write_stdin({session_id: 7, chars: '', yield_time_ms: 1000}));",
            ),
            reply("poll", "Script completed"),
            script(
                "mixed",
                "await tools.apply_patch(patch); await tools.view_image({path: 'a.png'});",
            ),
            reply("mixed", "Script completed"),
        ],
    );
    // A script that only polls a shell session reads as the poll; one that mixes tools stays a script.
    assert!(chains(dir.path()).contains(&serde_json::json!(["write_stdin", "exec"])));
}

#[test]
fn a_late_command_belongs_to_the_script_that_started_it() {
    let dir = tempfile::tempdir().unwrap();
    let timed = |row: Value, second: u32| {
        let mut row = row;
        row["timestamp"] = serde_json::json!(format!("2026-12-12T08:31:{second:02}.000Z"));
        row
    };
    // Script one starts `git status` through a helper and returns; script two starts later; then
    // `git status` ends, having started before script two did.
    repeated_codex_turn(
        dir.path(),
        &[
            timed(script("one", "await eval(load('run'))('git status');"), 0),
            timed(reply("one", "Script completed"), 2),
            timed(script("two", "await tools.apply_patch(patch);"), 5),
            timed(reply("two", "Script completed"), 6),
            code_mode_command("git status", 1.0, 9.0),
        ],
    );
    let chains = chains(dir.path());
    // Script one ran the command, so it is not a step; script two ran none, so it stays one.
    assert!(chains.contains(&serde_json::json!(["apply_patch", "git status"])));
    assert!(
        chains
            .iter()
            .all(|chain| !chain.to_string().contains("exec"))
    );
}
