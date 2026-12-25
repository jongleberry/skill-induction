use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn fixture(name: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/usage")
        .join(name)
        .to_str()
        .unwrap()
        .to_owned()
}

fn command(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_skill-induction"))
        .arg("usage")
        .args(args)
        .output()
        .unwrap()
}

fn usage(args: &[&str]) -> Value {
    let output = command(args);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn error(args: &[&str]) -> String {
    let output = command(args);
    assert_eq!(output.status.code(), Some(1));
    String::from_utf8(output.stderr).unwrap()
}

fn total<'a>(report: &'a Value, group: &str, value: &str) -> &'a Value {
    report["totals"][group]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row[&group[3..]] == value)
        .unwrap_or(&Value::Null)
}

// Calls, uncached input, 5-minute, 1-hour and unspecified cache writes, cache reads, output.
fn tokens(row: &Value) -> [u64; 7] {
    [
        "calls",
        "uncached_input",
        "cache_write_5m",
        "cache_write_1h",
        "cache_write_unspecified",
        "cache_read",
        "output",
    ]
    .map(|field| row[field].as_u64().unwrap())
}

fn database(dir: &Path, name: &str, sql: &str) -> PathBuf {
    // The vendors expose no fixture factory. These rows model their schemas.
    let path = dir.join(name);
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch(sql)
        .unwrap();
    path
}

fn claude(extra: &[&str]) -> Value {
    let (input, prices) = (fixture("claude"), fixture("prices.json"));
    let mut args = vec![
        "--harness",
        "claude",
        "--input",
        &input,
        "--prices",
        &prices,
    ];
    args.extend(extra);
    usage(&args)
}

#[test]
fn claude_responses_count_once_and_include_their_advisor() {
    let report = claude(&[]);
    // m1 is on two lines and in a fork; m6 is two passes of one model and one of another.
    let opus = total(&report, "by_model", "claude-opus-5-6");
    assert_eq!(tokens(opus), [7, 73, 0, 45500, 0, 27000, 431]);
    let dollars = 73.0 * 4e-6 + 45500.0 * 8e-6 + 27000.0 * 0.2e-6 + 431.0 * 20e-6;
    assert!((opus["list_price_usd"].as_f64().unwrap() - dollars).abs() < 1e-4);
    let advisor = total(&report, "by_model", "claude-fable-5-2");
    assert_eq!(tokens(advisor), [1, 1000, 0, 0, 0, 0, 50]);
    assert!(total(&report, "by_model", "<synthetic>").is_null());
    let activity = &report["harnesses"]["claude"];
    assert_eq!(activity["compactions"], 1);
    assert_eq!(activity["sessions"], 5);
    assert_eq!(activity["sessions_without_usage"], 1);
}

#[test]
fn a_cache_rewrite_reports_its_idle_gap_and_a_compaction_is_not_one() {
    let report = claude(&[]);
    assert_eq!(
        report["harnesses"]["claude"]["cache_rewrites"],
        json!([{"model": "claude-opus-5-6", "idle_before": "over_1h", "rewrites": 1, "tokens": 22020}])
    );
}

#[test]
fn escalations_are_grouped_by_command_with_their_refusals() {
    // The first push is refused by a hook, on a repeated line; the second ran and failed.
    let report = claude(&[]);
    assert_eq!(
        report["harnesses"]["claude"]["escalations_by_command"],
        json!({"git push": {"requests": 2, "denied": 1}})
    );
    let report = usage(&["--harness", "codex", "--input", &fixture("codex")]);
    let codex = &report["harnesses"]["codex"];
    assert_eq!(
        codex["escalations_by_command"],
        json!({
            "exec": {"requests": 1, "denied": 0},
            "git commit": {"requests": 1, "denied": 0},
            "git fetch": {"requests": 1, "denied": 0},
            "git push": {"requests": 1, "denied": 1},
        })
    );
    assert_eq!(
        codex["sandbox_escalations"],
        json!({"requests": 4, "denied": 1})
    );
}

#[test]
fn prices_depend_on_the_prompt_size_and_a_missing_rate_leaves_a_row_unpriced() {
    let report = claude(&[]);
    // One request is over the 100k limit and one is exactly at it.
    let haiku = total(&report, "by_model", "claude-haiku-5-5-20260901");
    assert_eq!(haiku["list_price_usd"], 0.51);
    // The Sonnet entry has no cache-write rate, and the other model has no entry.
    for model in ["claude-sonnet-5-6", "claude-unlisted"] {
        let row = total(&report, "by_model", model);
        assert_eq!(row["list_price_usd"], "unpriced");
        assert_eq!(row["unpriced_calls"], 1);
    }
    let grok = usage(&[
        "--harness",
        "grok",
        "--input",
        &fixture("grok"),
        "--prices",
        &fixture("prices.json"),
    ]);
    // A turn of several requests has no known prompt size, so a tiered price cannot apply.
    assert_eq!(
        total(&grok, "by_context", "unknown")["list_price_usd"],
        "unpriced"
    );
    assert_eq!(
        total(&grok, "by_context", "up_to_50k")["list_price_usd"],
        0.001
    );
}

#[test]
fn the_shipped_price_file_loads() {
    let prices = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("plugins/skill-induction/skills/skill-induction/references/prices.json");
    let input = fixture("claude");
    let report = usage(&[
        "--harness",
        "claude",
        "--input",
        &input,
        "--prices",
        prices.to_str().unwrap(),
    ]);
    assert_eq!(
        total(&report, "by_model", "claude-sonnet-5-6")["unpriced_calls"],
        0
    );
}

#[test]
fn sessions_are_grouped_by_type_directory_and_repository() {
    let report = claude(&[]);
    for (group, name, calls) in [
        ("by_session_type", "interactive", 8),
        ("by_session_type", "subagent", 2),
        ("by_session_type", "headless", 2),
        ("by_directory", "code_review", 1),
        ("by_directory", "temporary", 1),
        ("by_directory", "project", 10),
        // Nothing here names the deleted worktree's repository, so its directory name stands in.
        ("by_repository", "app", 8),
    ] {
        assert_eq!(total(&report, group, name)["calls"], calls, "{name}");
    }
    let report = claude(&["--exclude-temporary"]);
    assert!(total(&report, "by_directory", "temporary").is_null());
    assert_eq!(total(&report, "by_directory", "code_review")["calls"], 1);
}

#[test]
fn codex_counts_a_response_once_and_names_the_approval_reviewer() {
    let dir = tempfile::tempdir().unwrap();
    // One scan of both harnesses, so Codex's Git remote names the deleted Claude worktree.
    let projects = dir.path().join("projects");
    fs::create_dir(&projects).unwrap();
    fs::copy(fixture("claude/main.jsonl"), projects.join("main.jsonl")).unwrap();
    let (codex, claude) = (fixture("codex"), projects.to_str().unwrap());
    let report = usage(&["--input", &codex, "--input", claude, "--jobs", "1"]);
    assert_eq!(
        tokens(total(&report, "by_harness", "codex")),
        [6, 1500, 0, 0, 0, 1900, 54]
    );
    for name in ["approval_reviewer", "subagent", "headless", "unknown"] {
        assert_eq!(total(&report, "by_session_type", name)["calls"], 1);
    }
    assert_eq!(report["harnesses"]["codex"]["compactions"], 1);
    let repositories: Vec<_> = report["totals"]["by_repository"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["repository"].as_str().unwrap())
        .collect();
    assert_eq!(repositories, ["github.com/example/app"; 2]);
}

#[test]
fn grok_turns_count_their_requests() {
    let report = usage(&["--harness", "grok", "--input", &fixture("grok")]);
    assert_eq!(
        tokens(total(&report, "by_model", "grok-example")),
        [4, 3800, 0, 0, 0, 6200, 20]
    );
    assert_eq!(report["harnesses"]["grok"]["compactions"], 2);
    let dir = tempfile::tempdir().unwrap();
    let history = dir.path().join("chat_history.jsonl");
    fs::write(&history, "").unwrap();
    let args = ["--harness", "grok", "--input", dir.path().to_str().unwrap()];
    assert_eq!(usage(&args)["harnesses"]["grok"]["sessions"], 0);
    fs::write(dir.path().join("usage.json"), "{").unwrap();
    assert_eq!(usage(&args)["skipped_sources"], 1);
}

#[cfg(unix)]
#[test]
fn an_unreadable_grok_sidecar_skips_the_session() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("chat_history.jsonl"), "").unwrap();
    let sidecar = dir.path().join("usage.json");
    fs::write(&sidecar, "{}").unwrap();
    fs::set_permissions(&sidecar, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::File::open(&sidecar).is_ok() {
        return; // Root reads it anyway.
    }
    let report = usage(&["--harness", "grok", "--input", dir.path().to_str().unwrap()]);
    assert_eq!(report["skipped_sources"], 1);
}

#[test]
fn requests_without_a_time_are_kept() {
    let input = fixture("claude-untimed.jsonl");
    let report = usage(&["--harness", "claude", "--input", &input, "--since", "5"]);
    // Without a time, or a split by lifetime, neither is guessed.
    assert_eq!(
        tokens(total(&report, "by_session_type", "unknown")),
        [2, 0, 0, 0, 20000, 0, 2]
    );
    assert_eq!(
        report["harnesses"]["claude"]["cache_rewrites"][0]["idle_before"],
        "unknown"
    );
}

#[test]
fn devin_counts_every_branch_once_and_adds_cache_reads_to_the_input() {
    let dir = tempfile::tempdir().unwrap();
    let native = dir.path().join("devin");
    let transcripts = dir.path().join("transcripts");
    fs::create_dir(&native).unwrap();
    fs::create_dir(&transcripts).unwrap();
    let sql = include_str!("fixtures/usage/devin.sql");
    let path = database(&native, "sessions.db", sql);
    let export = transcripts.join("s.json");
    fs::copy(fixture("devin-export.json"), &export).unwrap();
    let report = usage(&["--input", dir.path().to_str().unwrap()]);
    let devin = total(&report, "by_harness", "devin");
    // The export repeats a native session.
    assert_eq!(tokens(devin), [3, 111, 0, 0, 50, 1952, 18]);
    assert_eq!(report["harnesses"]["devin"]["compactions"], Value::Null);
    assert_eq!(report["harnesses"]["devin"]["skipped_records"], 1);
    let args = ["--harness", "devin", "--input"];
    let report = usage(&[&args[..], &[export.to_str().unwrap()]].concat());
    assert_eq!(
        tokens(total(&report, "by_harness", "devin")),
        [1, 200, 0, 0, 0, 300, 9]
    );
    fs::write(&path, "not a database, and longer than a header".repeat(9)).unwrap();
    fs::write(&export, "{}").unwrap();
    let report = usage(&["--input", dir.path().to_str().unwrap()]);
    assert_eq!(report["skipped_sources"], 2);
}

#[test]
fn antigravity_joins_each_response_to_its_model() {
    let dir = tempfile::tempdir().unwrap();
    let path = database(dir.path(), "t.db", include_str!("fixtures/usage/agy.sql"));
    let args = ["--harness", "agy", "--input", path.to_str().unwrap()];
    let report = usage(&args);
    assert_eq!(
        tokens(total(&report, "by_model", "gemini-example")),
        [1, 100, 0, 0, 0, 900, 7]
    );
    assert_eq!(total(&report, "by_directory", "project")["calls"], 1);
    assert_eq!(
        report["harnesses"]["agy"]["escalations_by_command"],
        json!({"git push": {"requests": 2, "denied": 1}})
    );
    assert_eq!(report["harnesses"]["agy"]["skipped_records"], 1);
    let later = usage(&[&args[..], &["--since", "1796889601"]].concat());
    assert_eq!(later["harnesses"]["agy"]["sessions"], 0);
    assert_eq!(
        later["harnesses"]["agy"]["sandbox_escalations"]["requests"],
        2
    );
    let legacy = dir.path().join("old.pb");
    fs::write(&legacy, "").unwrap();
    let report = usage(&["--harness", "agy", "--input", legacy.to_str().unwrap()]);
    assert_eq!(report["skipped_sources"], 1);
}

#[cfg(unix)]
#[test]
fn a_wal_database_in_a_read_only_directory_is_read_with_its_unmerged_writes() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    for (harness, file, sql, calls) in [
        ("agy", "t.db", include_str!("fixtures/usage/agy.sql"), 1),
        (
            "devin",
            "sessions.db",
            include_str!("fixtures/usage/devin.sql"),
            3,
        ),
    ] {
        let live = dir.path().join(harness);
        fs::create_dir(&live).unwrap();
        let path = database(&live, file, "PRAGMA journal_mode = WAL;");
        let writer = rusqlite::Connection::open(&path).unwrap();
        writer.execute_batch(sql).unwrap();
        // The open writer keeps its rows in the WAL until a checkpoint merges them.
        for merged in [false, true] {
            if merged {
                writer
                    .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
                    .unwrap();
            }
            // The name needs escaping in a SQLite URI.
            let sealed = dir.path().join(format!("{harness} {merged} 100%#?"));
            fs::create_dir(&sealed).unwrap();
            let input = sealed.join(file);
            fs::copy(&path, &input).unwrap();
            if !merged {
                let wal = format!("{file}-wal");
                fs::copy(live.join(&wal), sealed.join(&wal)).unwrap();
            }
            fs::set_permissions(&sealed, fs::Permissions::from_mode(0o555)).unwrap();
            let report = usage(&["--harness", harness, "--input", input.to_str().unwrap()]);
            fs::set_permissions(&sealed, fs::Permissions::from_mode(0o755)).unwrap();
            assert_eq!(report["skipped_source_examples"], json!([]), "{harness}");
            let total = total(&report, "by_harness", harness);
            assert_eq!(total["calls"], calls, "{harness} merged: {merged}");
        }
    }
}

#[test]
fn a_session_wholly_before_the_cutoff_is_not_one_without_usage() {
    let dir = tempfile::tempdir().unwrap();
    let sql = include_str!("fixtures/usage/devin.sql");
    let native = dir.path().join("devin");
    let transcripts = dir.path().join("transcripts");
    fs::create_dir(&native).unwrap();
    fs::create_dir(&transcripts).unwrap();
    // Its first session has later messages; its second ends before the cutoff.
    let path = database(&native, "sessions.db", sql);
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch(
            "INSERT INTO sessions VALUES ('unmetered', '/home/dev/app', 0);
             INSERT INTO message_nodes VALUES ('unmetered', 0, NULL, '{\"role\":\"user\"}', 1796889602);",
        )
        .unwrap();
    // An export of the earlier session stays a copy, even with a request after the cutoff.
    let export = fs::read_to_string(fixture("devin-export.json")).unwrap();
    let later = export.replace("2026-12-10T08:00:00Z", "2026-12-10T09:00:00Z");
    assert_ne!(later, export);
    fs::write(transcripts.join("s.json"), later).unwrap();
    let input = dir.path().to_str().unwrap();
    let report = usage(&["--since", "1796889601", "--input", input]);
    let devin = &report["harnesses"]["devin"];
    assert_eq!(total(&report, "by_harness", "devin")["calls"], 2);
    assert_eq!(devin["sessions"], 1);
    assert_eq!(devin["sessions_without_usage"], 1);

    let path = database(dir.path(), "t.db", include_str!("fixtures/usage/agy.sql"));
    let input = path.to_str().unwrap();
    let report = usage(&[
        "--harness",
        "agy",
        "--since",
        "1796889700",
        "--input",
        input,
    ]);
    assert_eq!(report["harnesses"]["agy"], Value::Null);
}

#[test]
fn a_prompt_over_the_limit_takes_the_long_context_price() {
    let prices = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("plugins/skill-induction/skills/skill-induction/references/prices.json");
    let input = fixture("codex-long");
    let args = ["--harness", "codex", "--input", &input, "--prices"];
    let report = usage(&[&args[..], &[prices.to_str().unwrap()]].concat());
    let cost = |size| total(&report, "by_context", size)["list_price_usd"].clone();
    // The published rate doubles past 272,000 input tokens.
    assert_eq!(cost("up_to_272k"), 0.544);
    assert_eq!(cost("up_to_400k"), 1.088);
}

#[test]
fn a_copied_request_still_precedes_the_next_one_in_its_fork() {
    let report = usage(&["--harness", "claude", "--input", &fixture("claude-fork")]);
    // The original is read first, so the fork's copy of its request adds no call.
    assert_eq!(total(&report, "by_harness", "claude")["calls"], 2);
    assert_eq!(
        report["harnesses"]["claude"]["cache_rewrites"][0]["rewrites"],
        1
    );
}

#[test]
fn the_cutoff_applies_to_requests_and_to_unchanged_files() {
    // 10:00 UTC on the fixtures' day: m3, m4, m6's three passes, and m7.
    let report = claude(&["--since", "1796896800"]);
    assert_eq!(total(&report, "by_harness", "claude")["calls"], 6);
    let args = ["--harness", "codex", "--input", &fixture("codex")];
    let report = usage(&[&args[..], &["--since", "1796889700"]].concat());
    assert_eq!(total(&report, "by_harness", "codex")["calls"], 1);
    let report = claude(&["--since", "99999999999"]);
    assert_eq!(report["rows"], json!([]));
    assert_eq!(report["harnesses"], json!({}));
}

fn host(dir: &Path, name: &str, input: &str, harness: &str, extra: &[&str]) -> PathBuf {
    let path = dir.join(format!("{name}.json"));
    let input = fixture(input);
    let mut args = vec!["--harness", harness, "--input", &input];
    args.extend(["--host", name, "--report", path.to_str().unwrap()]);
    args.extend(extra);
    assert!(command(&args).status.success());
    path
}

#[test]
fn merging_adds_hosts_and_prices_the_sum() {
    let dir = tempfile::tempdir().unwrap();
    let a = host(dir.path(), "a", "claude", "claude", &[]);
    let b = host(dir.path(), "b", "claude", "claude", &[]);
    let c = host(dir.path(), "c", "grok", "grok", &[]);
    let d = host(dir.path(), "d", "devin-export.json", "devin", &[]);
    let merged = dir.path().join("merged.json");
    let prices = fixture("prices.json");
    let mut args = vec!["--prices", &prices, "--report", merged.to_str().unwrap()];
    for path in [&a, &b, &c, &d] {
        args.extend(["--merge", path.to_str().unwrap()]);
    }
    // A second merge replaces the first.
    for _ in 0..2 {
        assert!(command(&args).status.success());
    }
    let merged: Value = serde_json::from_slice(&fs::read(&merged).unwrap()).unwrap();
    let single = claude(&[]);
    assert_eq!(merged["hosts"], json!(["a", "b", "c", "d"]));
    let (one, both) = (
        total(&single, "by_harness", "claude"),
        total(&merged, "by_harness", "claude"),
    );
    assert_eq!(tokens(both), tokens(one).map(|count| count * 2));
    let price = |row: &Value| row["list_price_usd"].as_f64().unwrap();
    assert!((price(both) - 2.0 * price(one)).abs() < 1e-3);
    assert_eq!(total(&merged, "by_host", "c")["harness"], "grok");
    let activity = &merged["harnesses"]["claude"];
    assert_eq!(activity["compactions"], 2);
    // Devin records no compactions, which is not the same as none.
    assert_eq!(merged["harnesses"]["devin"]["compactions"], Value::Null);
    assert_eq!(activity["sandbox_escalations"]["denied"], 2);
    assert_eq!(activity["cache_rewrites"][0]["rewrites"], 2);
}

#[test]
fn merging_refuses_reports_that_do_not_add_up() {
    let dir = tempfile::tempdir().unwrap();
    let a = host(dir.path(), "a", "grok", "grok", &[]);
    let a = a.to_str().unwrap();
    let later = host(dir.path(), "later", "grok", "grok", &["--since", "5"]);
    let old = dir.path().join("old.json");
    let mut report: Value = serde_json::from_slice(&fs::read(a).unwrap()).unwrap();
    report["analyzer_version"] = 1.into();
    report["hosts"] = json!(["old"]);
    fs::write(&old, report.to_string()).unwrap();
    for (other, message) in [
        (a, "distinct --host"),
        (later.to_str().unwrap(), "same --since"),
        (old.to_str().unwrap(), "version mismatch"),
    ] {
        assert!(error(&["--merge", a, "--merge", other]).contains(message));
    }
    error(&["--merge", dir.path().join("missing.json").to_str().unwrap()]);
}

#[test]
fn a_report_never_replaces_a_transcript_price_file_or_unrelated_file() {
    let dir = tempfile::tempdir().unwrap();
    let copy = |name: &str, from: &str| {
        let path = dir.path().join(name);
        fs::copy(fixture(from), &path).unwrap();
        path.to_str().unwrap().to_owned()
    };
    let transcript = copy("t.jsonl", "claude/main.jsonl");
    let prices = copy("prices.json", "prices.json");
    for target in [&transcript, &prices] {
        let before = fs::read(target).unwrap();
        let args = ["--harness", "claude", "--input", &transcript];
        let excluded = ["--prices", &prices, "--exclude", "t.jsonl"];
        error(&[&args[..], &excluded, &["--report", target]].concat());
        assert_eq!(&fs::read(target).unwrap(), &before);
    }
    let args = ["--harness", "claude", "--input", &transcript];
    let report = usage(&[&args[..], &["--exclude", "t.jsonl"]].concat());
    assert_eq!(report["rows"], json!([]));
}

#[test]
fn a_bad_price_file_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("prices.json");
    let name = path.to_str().unwrap();
    assert!(error(&["--prices", name]).contains("open"));
    let good: Value = serde_json::from_slice(&fs::read(fixture("prices.json")).unwrap()).unwrap();
    let mut version = good.clone();
    version["version"] = 2.into();
    let mut limit = good.clone();
    limit["models"][3]["long_context"]["above_context_tokens"] = 128_000.into();
    let mut field = good;
    field["models"][0]["rates"]["cached"] = 1.into();
    for (content, message) in [
        (version, "unsupported price file version"),
        (limit, "above_context_tokens"),
        (field, "invalid price file"),
    ] {
        fs::write(&path, content.to_string()).unwrap();
        assert!(error(&["--prices", name]).contains(message));
    }
}
