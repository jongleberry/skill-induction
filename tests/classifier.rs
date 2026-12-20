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
