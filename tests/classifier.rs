use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

fn rules() -> Value {
    json!({
        "version":1,
        "normalize":{"wrappers":["env","exec"],"wrappers_with_value":["timeout"],"wrapper_prefixes":["pkg run"]},
        "shell":{"skip_exit_codes":[130],"skip_error_patterns":["denied"],"skip_if_any_part":["^status"],"skip_if_last_part":["^grep"],
        "journal":[{"label":"{job}","pattern":"^verify (?P<job>build|test)"}]},
        "mcp":{"skip_servers":["ignored"],"skip_error_patterns":["refused"]},
        "cases":[]
    })
}
fn invoke(dir: &Path, args: &[&str], ok: bool) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_skill-induction"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    let error = String::from_utf8(out.stderr).unwrap();
    assert_eq!(out.status.success(), ok, "{error}");
    if ok {
        String::from_utf8(out.stdout).unwrap()
    } else {
        error
    }
}
#[test]
fn cases_and_validation() {
    let tmp = tempfile::tempdir().unwrap();
    let check = |rules: &Value, ok| {
        fs::write(tmp.path().join("rules"), rules.to_string()).unwrap();
        invoke(
            tmp.path(),
            &["--classifier", "rules", "--check-classifier"],
            ok,
        )
    };
    assert!(invoke(tmp.path(), &["--classifier", "absent"], false).contains("absent"));
    let mut r = rules();
    for (command, label) in [
        (
            "if (env A=b /bin/timeout 5 pkg run /bin/verify test && verify build",
            Some("test"),
        ),
        ("echo 'foo; verify build' && echo \"a|verify test\"", None),
        (
            "cat <<-'END'\nverify test\n\tEND\nverify build",
            Some("build"),
        ),
        ("cat <<END\nverify test\nEND\n", None),
        ("verify build || status | cat", None),
        ("verify build | grep x", None),
        ("verify test; grep x; cat", Some("test")),
        ("unlisted", None),
    ] {
        r["cases"].as_array_mut().unwrap().push(json!({"name":command,"failure":{"kind":"shell","command":command,"exit_code":1},"label":label}));
    }
    check(&r, true);
    r["cases"][0]["label"] = json!("wrong");
    r["cases"][1]["label"] = json!("wrong");
    let error = check(&r, false);
    assert!(error.contains("if (env") && error.contains("echo 'foo"));
    for (key, value) in [("typo", json!([])), ("skip_error_patterns", json!(["("]))] {
        let mut r = rules();
        r["shell"][key] = value;
        assert!(check(&r, false).contains(key));
    }
    r["shell"]["journal"][0]["label"] = json!("{missing}");
    assert!(check(&r, false).contains("label"));
    r["version"] = json!(2);
    assert!(check(&r, false).contains("version"));
}

#[test]
fn classify_cache_and_merge() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut r = rules();
    fs::write(dir.join("rules"), r.to_string()).unwrap();
    let mut rows = Vec::new();
    for (i, (tool, command, error)) in [
        (
            "Bash",
            "verify test",
            "Exit code 1\n\n$ verify test\nwarning: SECRET_OUTPUT\nfailed   /a/b 32 abcd0123 'value'",
        ),
        (
            "Bash",
            "verify test",
            "Exit code 2\nfailed /x/y 89 efab0123 'new'\nSECRET_OUTPUT",
        ),
        ("Bash", "verify test", "Exit code 1\ndifferent"),
        ("Bash", "verify test", "Exit code 130"),
        ("Bash", "verify test", "denied"),
        ("mcp__demo__read", "", "invalid argument\nSECRET_OUTPUT"),
        ("mcp__demo__read", "", "invalid argument\nmore detail"),
        ("mcp__demo__read", "", "missing field"),
        ("mcp__demo__read", "", "cancelled"),
        ("mcp__demo__read", "", "refused"),
        ("mcp__ignored__read", "", "error"),
        ("Read", "", "error"),
    ]
    .iter()
    .enumerate()
    {
        rows.push(json!({"type":"assistant","sessionId":"demo","message":{"model":"tiny","content":[{"type":"tool_use","name":tool,"input":{"command":command},"id":i.to_string()}]}}).to_string());
        rows.push(json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":i.to_string(),"is_error":true,"content":error}]}}).to_string());
    }
    fs::write(dir.join("test.jsonl"), rows.join("\n")).unwrap();
    let scan = |host| {
        let out = invoke(
            dir,
            &[
                "--classifier",
                "rules",
                "--host",
                host,
                "--input",
                "test.jsonl",
                "--harness",
                "claude",
                "--state",
                "state",
                "--all",
            ],
            true,
        );
        assert!(!out.contains("SECRET_OUTPUT"));
        assert!(
            !fs::read_to_string(dir.join("state"))
                .unwrap()
                .contains("SECRET_OUTPUT")
        );
        fs::write(dir.join(host), &out).unwrap();
        serde_json::from_str::<Value>(&out).unwrap()
    };
    let a = scan("alpha");
    assert_eq!(a["journal_failures"].as_array().unwrap().len(), 3);
    assert_eq!(a["journal_failures"][0]["occurrences"], 3);
    assert_eq!(a["skipped_failures"][0]["occurrences"], 3);
    scan("beta");
    let merge = |host, ok| {
        invoke(
            dir,
            &["--merge-failures", "alpha", "--merge-failures", host],
            ok,
        )
    };
    let merged: Value = serde_json::from_str(&merge("beta", true)).unwrap();
    let g = &merged["journal_failures"][0];
    assert_eq!(g["hosts"], json!({"alpha":3,"beta":3}));
    assert_eq!(
        g["top_errors"],
        json!([{"line":"failed # # # #","occurrences":4},{"line":"different","occurrences":2}])
    );
    let mcp = &merged["journal_failures"][1];
    assert_eq!(mcp["signature"], "invalid argument");
    assert_eq!(mcp["occurrences"], 4);
    assert_eq!(merged["journal_failures"][2]["signature"], "missing field");
    assert_eq!(g["sessions"], 2);
    assert_eq!(g["transcripts"], 2);
    assert_eq!(g["models_by_harness"]["claude"]["models"]["tiny"], 6);
    assert_eq!(merged["skipped_failures"][0]["occurrences"], 6);
    assert!(merge("alpha", false).contains("distinct"));
    r["shell"]["journal"] = json!([]);
    let mut b = a.clone();
    b["host"] = json!("partial");
    b["skipped_truncated"] = json!(true);
    fs::write(dir.join("partial"), b.to_string()).unwrap();
    assert!(merge("partial", false).contains("--all"));
    fs::write(dir.join("rules"), r.to_string()).unwrap();
    assert_eq!(
        scan("gamma")["journal_failures"][0]["label"],
        "mcp__demo__read"
    );
    assert!(merge("gamma", false).contains("mismatch"));
}

#[test]
fn collects_native_results_across_harnesses() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("rules"), rules().to_string()).unwrap();
    for child in ["transcripts", "conversations", "sessions", "grok"] {
        fs::create_dir(dir.join(child)).unwrap();
    }
    let db = rusqlite::Connection::open(dir.join("conversations/run.db")).unwrap();
    db.execute_batch(include_str!("fixtures/conversations/agy.sql"))
        .unwrap();
    // Same-length replacement in the encoded command and its receipt.
    db.execute_batch("UPDATE steps SET metadata=CAST(replace(metadata,'mkdir example','verify test  ') AS BLOB),step_payload=CAST(replace(step_payload,'code 0','code 1') AS BLOB) WHERE idx=2").unwrap();
    drop(db);
    fs::write(dir.join("transcripts/run.json"),json!({"session_id":"dev","steps":[{"source":"agent",
        "tool_calls":[{"tool_call_id":"a","function_name":"exec","arguments":{"command":"verify test"}}],
        "observation":{"results":[{"source_call_id":"a","exit_code":3,"content":"failed"}]}}]}).to_string()).unwrap();
    fs::write(dir.join("sessions/rollout-run.jsonl"),r#"{"type":"response_item","payload":{"type":"function_call","name":"exec_command","arguments":{"cmd":"verify test"},"call_id":"a"}}
{"type":"response_item","payload":{"type":"function_call_output","call_id":"a","output":"Process exited with code 1"}}
{"type":"response_item","payload":{"type":"function_call","name":"mcp__demo__read","call_id":"b"}}
{"type":"response_item","payload":{"type":"function_call_output","call_id":"b","output":{"status":"aborted"}}}"#).unwrap();
    let mut lines = Vec::new();
    for i in 0..14 {
        let cmd = if i < 2 {
            "verify \\\ntest".into()
        } else {
            format!("cmd{i}")
        };
        lines.push(json!({"type":"assistant","tool_calls":[{"name":"bash","id":i.to_string(),"arguments":{"command":cmd}}]}).to_string());
        lines.push(json!({"type":"tool_result","tool_call_id":i.to_string(),"exit_code":i.min(1),"content":"failed"}).to_string());
    }
    fs::write(dir.join("grok/chat_history.jsonl"), lines.join("\n")).unwrap();
    let report: Value = serde_json::from_str(&invoke(
        dir,
        &["--input", ".", "--classifier", "rules"],
        true,
    ))
    .unwrap();
    assert_eq!(report["skipped_truncated"], true);
    assert_eq!(report["skipped_failures"].as_array().unwrap().len(), 10);
    let groups = report["journal_failures"].as_array().unwrap();
    assert_eq!(groups.len(), 1, "{report}");
    assert_eq!(groups[0]["occurrences"], 4);
    assert_eq!(
        groups[0]["harnesses"],
        json!(["codex", "grok", "agy", "devin"])
    );
    assert_eq!(groups[0]["examples"].as_array().unwrap().len(), 3);
}

#[test]
fn merge_ranks_lines_across_hosts_before_limiting() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("rules"), rules().to_string()).unwrap();
    for host in ["east", "west"] {
        let mut rows = Vec::new();
        for line in ["a", "b", "c", "d", "e", "shared"] {
            let error = if line == "shared" {
                "界".repeat(125)
            } else {
                format!("{host} {line}")
            };
            let id = rows.len().to_string();
            rows.push(json!({"type":"assistant","message":{"content":[{"type":"tool_use","name":"Bash","input":{"command":"verify build"},"id":id}]}}).to_string());
            rows.push(json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":id,"is_error":true,"content":format!("Exit code 1\n{error}")}]}}).to_string());
        }
        fs::write(dir.join("calls.jsonl"), rows.join("\n")).unwrap();
        invoke(
            dir,
            &[
                "--classifier",
                "rules",
                "--host",
                host,
                "--input",
                "calls.jsonl",
                "--harness",
                "claude",
                "--all",
                "--report",
                host,
            ],
            true,
        );
    }
    let combined: Value = serde_json::from_str(&invoke(
        dir,
        &["--merge-failures", "east", "--merge-failures", "west"],
        true,
    ))
    .unwrap();
    let group = &combined["journal_failures"][0];
    assert_eq!(group["top_errors"].as_array().unwrap().len(), 5);
    assert_eq!(
        group["top_errors"][0],
        json!({"line":"界".repeat(120),"occurrences":2})
    );
    assert!(group.get("additional_errors").is_none());
}

fn codex_report(rows: &[Value]) -> Value {
    codex_report_with(&rules(), rows)
}

fn codex_report_with(rules: &Value, rows: &[Value]) -> Value {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("rules"), rules.to_string()).unwrap();
    fs::write(
        dir.join("rollout-test.jsonl"),
        rows.iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\n"),
    )
    .unwrap();
    let out = invoke(
        dir,
        &[
            "--classifier",
            "rules",
            "--input",
            "rollout-test.jsonl",
            "--state",
            "state",
        ],
        true,
    );
    for text in [&out, &fs::read_to_string(dir.join("state")).unwrap()] {
        assert!(!text.contains("alice"));
    }
    serde_json::from_str(&out).unwrap()
}

fn call(id: &str, name: &str, args: Value) -> Value {
    json!({"type":"response_item","payload":{"type":"function_call","name":name,"call_id":id,"arguments":args.to_string()}})
}
fn result(id: &str, output: Value) -> Value {
    json!({"type":"response_item","payload":{"type":"function_call_output","call_id":id,"output":output}})
}

#[test]
fn codex_completion_uses_launch_context_once_across_turns() {
    let running = json!("Process running with session ID 42");
    let done = json!("Process exited with code 1\nbuild failed");
    let poll = |id| call(id, "functions.write_stdin", json!({"session_id":42}));
    let report = codex_report(&[
        json!({"type":"turn_context","payload":{"model":"launch"}}),
        call("a", "functions.exec_command", json!({"cmd":"verify build"})),
        result("a", running.clone()),
        poll("b"),
        result("b", running),
        json!({"type":"event_msg","payload":{"type":"task_complete"}}),
        json!({"type":"turn_context","payload":{"model":"poll"}}),
        poll("c"),
        result("c", done.clone()),
        poll("d"),
        result("d", done),
    ]);
    let g = &report["journal_failures"][0];
    assert_eq!(g["occurrences"], 1);
    assert_eq!(g["label"], "build");
    assert_eq!(g["examples"][0]["location"]["line"], 2);
    assert_eq!(g["examples"][0]["model"], "launch");
    assert_eq!(report["skipped_failures"], json!([]));
}

#[test]
fn codex_headers_are_not_error_lines() {
    let report = codex_report(&[
        call("a", "exec_command", json!({"cmd":"verify test"})),
        result(
            "a",
            json!(
                "Chunk ID: abc123\nWall time: 2 seconds\nProcess exited with code 1\nOriginal token count: 9\nOutput:\nExit code: 1\nmissing field"
            ),
        ),
    ]);
    assert_eq!(
        report["journal_failures"][0]["top_errors"][0]["line"],
        "missing field"
    );
}

#[test]
fn contractions_preserve_words_and_scrub_quoted_values() {
    let report = codex_report(&[
        call("a", "mcp__demo__read", json!({})),
        result("a", json!({"is_error":true,"content":"can't find 'alice'"})),
    ]);
    assert_eq!(report["journal_failures"][0]["signature"], "can't find #");
}

#[test]
fn mcp_namespace_is_removed_for_both_labels_and_exclusions() {
    let error = json!({"is_error":true,"content":"missing field"});
    let report = codex_report(&[
        call("a", "functions.mcp__demo__read", json!({})),
        result("a", error.clone()),
        call("b", "mcp__demo__read", json!({})),
        result("b", error.clone()),
        call("c", "functions.mcp__ignored__read", json!({})),
        result("c", error),
    ]);
    assert_eq!(report["journal_failures"].as_array().unwrap().len(), 1);
    assert_eq!(report["journal_failures"][0]["label"], "mcp__demo__read");
    assert_eq!(report["journal_failures"][0]["occurrences"], 2);
    assert_eq!(report["skipped_failures"][0]["kind"], "mcp");
}

#[test]
fn merge_preserves_inputs_transcripts_and_sidecars() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("rules"), rules().to_string()).unwrap();
    fs::write(dir.join("rollout-test.jsonl"), "{}").unwrap();
    fs::write(dir.join("events.jsonl"), "{}").unwrap();
    invoke(
        dir,
        &[
            "--classifier",
            "rules",
            "--input",
            "rollout-test.jsonl",
            "--host",
            "one",
            "--report",
            "host.json",
        ],
        true,
    );
    invoke(
        dir,
        &["--merge-failures", "host.json", "--report", "combined.json"],
        true,
    );
    let merged: Value =
        serde_json::from_slice(&fs::read(dir.join("combined.json")).unwrap()).unwrap();
    assert_eq!(merged["journal_failures"], json!([]));
    for name in ["host.json", "rollout-test.jsonl", "events.jsonl"] {
        let before = fs::read(dir.join(name)).unwrap();
        assert!(
            invoke(
                dir,
                &["--merge-failures", "host.json", "--report", name],
                false
            )
            .contains("output path")
        );
        assert_eq!(fs::read(dir.join(name)).unwrap(), before);
    }
}

#[cfg(unix)]
#[test]
fn classifier_symlink_and_target_are_protected() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("rules"), rules().to_string()).unwrap();
    std::os::unix::fs::symlink("rules", dir.join("link")).unwrap();
    for flag in ["--report", "--state"] {
        for name in ["rules", "link"] {
            assert!(
                invoke(
                    dir,
                    &["--input", ".", "--classifier", "link", flag, name],
                    false
                )
                .contains("output path")
            );
            assert!(dir.join("link").is_symlink());
            assert_eq!(
                fs::read_to_string(dir.join("rules")).unwrap(),
                rules().to_string()
            );
        }
    }
}

fn chunked_command(first: &str, middle: &str, last: &str) -> Value {
    let running = |s: &str| {
        json!(format!(
            "Chunk ID: abc\nWall time: 1 seconds\nProcess running with session ID 7\nOriginal token count: 10\nOutput:\n{s}"
        ))
    };
    codex_report(&[
        call("start", "exec_command", json!({"cmd":"verify test"})),
        result("start", running(first)),
        call("poll", "write_stdin", json!({"session_id":7})),
        result("poll", running(middle)),
        call("done", "write_stdin", json!({"session_id":7})),
        result(
            "done",
            json!(format!("Process exited with code 1\nOutput:\n{last}")),
        ),
    ])
}

#[test]
fn error_looking_launch_keeps_the_command_and_first_diagnostic() {
    let report = chunked_command(
        "cat: x: No such file or directory\n",
        "still working\n",
        "tail",
    );
    let group = &report["journal_failures"][0];
    assert_eq!(group["label"], "test");
    assert_eq!(
        group["top_errors"][0]["line"],
        "cat: x: No such file or directory"
    );
    assert_eq!(group["examples"][0]["location"]["line"], 1);
    assert_eq!(group["occurrences"], 1);
    assert_eq!(report["skipped_failures"], json!([]));
}

#[test]
fn running_output_cannot_end_the_session_and_poll_errors_survive() {
    let report = chunked_command("", "Exit code: 130\nmissing input\n", "tail");
    assert_eq!(
        report["journal_failures"][0]["top_errors"][0]["line"],
        "missing input"
    );
    assert_eq!(report["skipped_failures"], json!([]));
}

#[test]
fn earlier_chunks_can_exclude_a_failed_command() {
    for (first, middle) in [
        ("denied", ""),
        ("working", "denied"),
        ("cancelled", ""),
        ("working", "aborted"),
    ] {
        let report = chunked_command(first, middle, "tail");
        assert_eq!(report["journal_failures"], json!([]));
        assert_eq!(
            report["skipped_failures"],
            json!([{"kind":"shell","command":"verify","occurrences":1}])
        );
    }
}

#[test]
fn session_budget_counts_characters_across_chunks() {
    let prefix = "界".repeat(8185);
    let report = chunked_command(&prefix, "denied", "tail");
    assert_eq!(report["journal_failures"], json!([]));
    let report = chunked_command(&prefix, "more text", "denied");
    assert_eq!(report["journal_failures"][0]["occurrences"], 1);
}

#[test]
fn a_line_split_across_polls_is_not_broken_by_a_newline() {
    let report = chunked_command("denied: permis", "sion denied", "tail");
    assert_eq!(report["journal_failures"], json!([]));
    assert_eq!(
        report["skipped_failures"],
        json!([{"kind":"shell","command":"verify","occurrences":1}])
    );
    let report = chunked_command("cannot open permis", "sion x\n", "tail");
    assert_eq!(
        report["journal_failures"][0]["top_errors"][0]["line"],
        "cannot open permission x"
    );
}

#[test]
fn merge_refuses_to_replace_any_file_that_is_not_a_failure_report() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("rules"), rules().to_string()).unwrap();
    fs::write(dir.join("audit.jsonl"), "{}\n{}").unwrap();
    invoke(
        dir,
        &[
            "--classifier",
            "rules",
            "--input",
            "audit.jsonl",
            "--harness",
            "codex",
            "--host",
            "one",
            "--report",
            "host.json",
        ],
        true,
    );
    let before = fs::read(dir.join("audit.jsonl")).unwrap();
    assert!(
        invoke(
            dir,
            &["--merge-failures", "host.json", "--report", "audit.jsonl"],
            false
        )
        .contains("output path")
    );
    assert_eq!(fs::read(dir.join("audit.jsonl")).unwrap(), before);
    for _ in 0..2 {
        invoke(
            dir,
            &["--merge-failures", "host.json", "--report", "combined.json"],
            true,
        );
    }
}

#[test]
fn skill_reference_example_passes_its_cases() {
    let doc = fs::read_to_string(
        "plugins/skill-induction/skills/skill-induction/references/failure-sweep.md",
    )
    .unwrap();
    let start = doc.find("```json\n").unwrap() + "```json\n".len();
    let example = &doc[start..start + doc[start..].find("```").unwrap()];
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("rules.json"), example).unwrap();
    invoke(
        tmp.path(),
        &["--classifier", "rules.json", "--check-classifier"],
        true,
    );
}

#[test]
fn code_mode_command_events_are_shell_calls_counted_once() {
    let rows: Vec<Value> = include_str!("fixtures/sessions/rollout-code-mode.jsonl")
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let report = codex_report(&rows);
    let groups = report["journal_failures"].as_array().unwrap();
    let group = |label: &str| groups.iter().find(|g| g["label"] == label).unwrap();
    // The event at line 13 repeats the classic call at line 11, so only the later events add.
    assert_eq!(group("build")["occurrences"], 3);
    assert_eq!(group("build")["examples"][0]["location"]["line"], 11);
    assert_eq!(group("build")["top_errors"][0]["line"], "build broke");
    assert_eq!(group("test")["occurrences"], 1);
    assert_eq!(group("test")["examples"][0]["location"]["line"], 4);
    assert_eq!(group("test")["top_errors"][0]["line"], "# tests failed");
    assert_eq!(groups.len(), 2);
}

#[test]
fn a_finished_classic_call_is_not_a_code_mode_wrapper() {
    let rows: Vec<Value> = include_str!("fixtures/sessions/rollout-code-mode.jsonl")
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("rollout-test.jsonl"), {
        let mut text = rows
            .iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        text.push('\n');
        text
    })
    .unwrap();
    let out = invoke(
        dir.path(),
        &["--input", "rollout-test.jsonl", "--harness", "codex"],
        true,
    );
    let report: Value = serde_json::from_str(&out).unwrap();
    // The classic call at line 11 fails and the event at line 14 retries it.
    let retry = report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|finding| {
            finding["kind"] == "retry" && finding["operations"] == json!(["verify", "exit 1"])
        })
        .unwrap();
    assert_eq!(retry["occurrences"], 2);
}

fn code_mode_event(script: &str, status: &str, output: &str, exit_code: Option<i64>) -> Value {
    let mut item = json!({
        "type": "CommandExecution",
        "command": ["/bin/zsh", "-lc", script],
        "status": status,
        "aggregated_output": output,
        "duration": {"secs": 1, "nanos": 0},
    });
    if let Some(code) = exit_code {
        item["exit_code"] = json!(code);
    }
    json!({"type": "event_msg", "payload": {"type": "item_completed", "item": item}})
}

fn code_mode_rows(events: Vec<Value>) -> Vec<Value> {
    let mut rows = vec![
        json!({"type": "session_meta", "payload": {"id": "synthetic-code-mode-edges"}}),
        json!({"type": "event_msg", "payload": {"type": "task_started"}}),
    ];
    rows.extend(events);
    rows.push(json!({"type": "event_msg", "payload": {"type": "task_complete"}}));
    rows
}

fn journal_labels(report: &Value) -> Vec<(String, u64)> {
    report["journal_failures"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| {
            (
                g["label"].as_str().unwrap().to_owned(),
                g["occurrences"].as_u64().unwrap(),
            )
        })
        .collect()
}

#[test]
fn a_non_shell_call_with_the_same_command_does_not_hide_a_code_mode_failure() {
    let rows = code_mode_rows(vec![
        json!({"type": "response_item", "payload": {"type": "function_call", "name": "notes_save", "call_id": "n", "arguments": "{\"command\": \"verify build\"}"}}),
        json!({"type": "response_item", "payload": {"type": "function_call_output", "call_id": "n", "output": "saved"}}),
        code_mode_event("verify build", "failed", "build broke", Some(1)),
    ]);
    assert_eq!(
        journal_labels(&codex_report(&rows)),
        [("build".to_owned(), 1)]
    );
}

#[test]
fn code_mode_output_reaches_the_rules_as_printed() {
    let mut rules = rules();
    rules["shell"]["skip_error_patterns"] = json!(["^flaky"]);
    let rows = code_mode_rows(vec![
        code_mode_event("verify build", "failed", "flaky network\n", Some(1)),
        code_mode_event("verify test", "failed", "3 tests failed\n", Some(1)),
    ]);
    // An anchored skip pattern sees the first printed line, so only the test failure is journaled.
    assert_eq!(
        journal_labels(&codex_report_with(&rules, &rows)),
        [("test".to_owned(), 1)]
    );
}

#[test]
fn a_code_mode_event_without_an_exit_code_ignores_printed_exit_lines() {
    let rows = code_mode_rows(vec![
        code_mode_event("verify build", "completed", "step 2\nExit code: 1\n", None),
        code_mode_event("verify test", "failed", "3 tests failed\n", Some(1)),
    ]);
    assert_eq!(
        journal_labels(&codex_report(&rows)),
        [("test".to_owned(), 1)]
    );
}

#[test]
fn a_code_mode_failure_that_prints_an_interruption_word_still_reaches_the_journal() {
    let rows = code_mode_rows(vec![code_mode_event(
        "verify test",
        "failed",
        "Cancelled 2 pending jobs\n3 tests failed\n",
        Some(1),
    )]);
    assert_eq!(
        journal_labels(&codex_report(&rows)),
        [("test".to_owned(), 1)]
    );
}

#[test]
fn reports_from_different_analyzer_versions_are_not_merged() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("rules"), rules().to_string()).unwrap();
    let row = json!({"type":"assistant","message":{"content":[{"type":"tool_use","name":"Bash","input":{"command":"verify build"},"id":"a"}]}});
    let result = json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"a","is_error":true,"content":"Exit code 1\nboom"}]}});
    fs::write(dir.join("calls.jsonl"), format!("{row}\n{result}")).unwrap();
    for host in ["east", "west"] {
        invoke(
            dir,
            &[
                "--classifier",
                "rules",
                "--host",
                host,
                "--input",
                "calls.jsonl",
                "--harness",
                "claude",
                "--all",
                "--report",
                host,
            ],
            true,
        );
    }
    let merge = ["--merge-failures", "east", "--merge-failures", "west"];
    let combined: Value = serde_json::from_str(&invoke(dir, &merge, true)).unwrap();
    assert_eq!(combined["journal_failures"][0]["occurrences"], 2);
    // The version is whatever the binary writes, so a bump does not need this test edited.
    let west: Value = serde_json::from_str(&fs::read_to_string(dir.join("west")).unwrap()).unwrap();
    let version = west["analyzer_version"].as_u64().unwrap();
    assert!(version > 0);
    assert_eq!(combined["analyzer_version"], version);

    let text = fs::read_to_string(dir.join("west")).unwrap();
    let field = format!("\"analyzer_version\":{version},");
    for changed in [
        text.replace(&field, &format!("\"analyzer_version\":{},", version + 1)),
        text.replace(&field, ""),
    ] {
        assert_ne!(changed, text);
        fs::write(dir.join("west"), changed).unwrap();
        assert!(invoke(dir, &merge, false).contains("analyzer version"));
    }
}
