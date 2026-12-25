use super::*;
use serde_json::json;

// A call without a structured exit code reads its status from the text.
fn classify_text(text: &str, failed: bool, shell: bool, search: bool) -> Outcome {
    classify(text, exit_code(text), failed, shell, search)
}

#[test]
fn normalizes_shell_commands_and_bounds_unknown_names() {
    assert_eq!(
        operation(
            "Bash",
            &json!({"command":"cd /tmp && MODE=test gh --verbose pr view 2"})
        ),
        ("gh pr view".into(), true, false)
    );
    assert_eq!(
        operation(
            "Bash",
            &json!({"command":"cd /tmp && gh -C /fixtures pr view 2"})
        )
        .0,
        "gh pr view"
    );
    assert_eq!(
        operation("Bash", &json!({"command":"gh pr view 2"})).0,
        "gh pr view"
    );
    assert_eq!(
        operation("Bash", &json!({"command":"git --version"})).0,
        "git"
    );
    assert_eq!(operation("Bash", &json!({"command":"${TOOL}"})).0, "shell");
    assert_eq!(operation("contains spaces", &Value::Null).0, "unknown_tool");
    assert_eq!(
        operation("Bash", &json!({"command":"cargo check"})).0,
        "cargo check"
    );
}

#[test]
fn recovers_implicit_turn_and_deduplicates_streamed_calls_and_usage() {
    let mut a = Analysis::default();
    let loc = Location::Line { line: 1 };
    a.result("orphan", "error", true);
    a.call("", "tool", &Value::Null, &loc);
    for _ in 0..2 {
        a.call("call", "tool", &Value::Null, &loc);
        a.usage("response", "model", 20000, 15000, &loc);
    }
    let session = a.finish("sample".into());
    assert_eq!(
        (session.turns, session.calls, session.usage_records),
        (1, 2, 1)
    );
    assert!(session.patterns.is_empty());
}

#[test]
fn retains_a_multistep_cycle_and_adjacent_argument_correction() {
    let mut a = Analysis::default();
    a.user();
    let invocations = [
        (
            1,
            "exec",
            json!({"cmd":"git --bad"}),
            "unknown option --bad",
        ),
        (2, "exec", json!({"cmd":"git --version"}), "ok"),
        (3, "observe", json!({"job_id":"a"}), "running"),
        (4, "pause", json!({"seconds":5}), "elapsed"),
        (5, "observe", json!({"job_id":"a"}), "running"),
        (6, "pause", json!({"seconds":5}), "elapsed"),
    ];
    for (line, name, args, output) in invocations {
        a.call(&line.to_string(), name, &args, &Location::Line { line });
        a.result(&line.to_string(), output, false);
    }
    let session = a.finish("cycle".into());
    let cycle = &session.patterns[&Pattern {
        kind: Kind::Cycle,
        operations: vec!["observe".into(), "pause".into()],
    }];
    assert_eq!(cycle.attempts, 2);
    assert_eq!(cycle.examples, [Location::Line { line: 3 }]);
    assert_eq!(
        session.patterns[&Pattern {
            kind: Kind::Retry,
            operations: vec!["git".into()]
        }]
            .attempts,
        1
    );
}

#[test]
fn recognizes_a_shell_command_failure_without_a_structured_status() {
    let location = Location::Line { line: 4 };
    let mut a = Analysis::default();
    a.call("known", "shell", &json!({"cmd":"missing"}), &location);
    a.result("known", "shell: command not found: missing", false);
    let session = a.finish("legacy".into());
    let failure = &session.patterns[&Pattern {
        kind: Kind::MissingCli,
        operations: vec!["missing".into()],
    }];
    assert_eq!(failure.examples, [location]);
}

#[test]
fn distinguishes_shell_exit_codes_from_ordinary_output() {
    assert!(
        classify_text(
            "Process exited with code 0\nunknown option in manual",
            false,
            true,
            false
        ) == Outcome::Success
    );
    assert!(classify_text("exit: 1", false, true, true) == Outcome::Ignored);
    assert!(classify_text("exit: 2", false, true, true) == Outcome::Failure(Kind::ToolFailure));
    assert!(
        classify_text("file does not exist", true, false, false)
            == Outcome::Failure(Kind::MissingInput)
    );
    assert!(
        classify_text("Operation not permitted", false, true, false)
            == Outcome::Failure(Kind::Sandbox)
    );
    assert!(classify_text("Operation not permitted", false, false, false) == Outcome::Success);
    assert!(
        classify_text("shell: command not found: missing", true, false, false)
            == Outcome::Failure(Kind::MissingCli)
    );
}

#[test]
fn parallel_calls_cannot_correct_a_failure_they_have_not_observed() {
    let mut analysis = Analysis::default();
    let args = json!({"cmd":"git status"});
    analysis.call("first", "exec", &args, &Location::Line { line: 1 });
    analysis.call("second", "exec", &args, &Location::Line { line: 2 });
    analysis.result("first", "exit: 2", true);
    analysis.result("second", "exit: 0", false);
    let session = analysis.finish("parallel".into());
    assert_eq!(session.calls, 2);
    assert!(
        session
            .patterns
            .keys()
            .any(|pattern| pattern.kind == Kind::ToolFailure)
    );
    assert!(
        !session
            .patterns
            .keys()
            .any(|pattern| pattern.kind == Kind::Retry)
    );
}

#[test]
fn labels_package_runner_calls_by_the_tool_they_run() {
    let label = |command: &str| operation("Bash", &json!({ "command": command })).0;
    assert_eq!(label("pnpm exec gh pr view 2"), "gh pr view");
    assert_eq!(
        label("npx --yes pr-shepherd https://x/pull/1"),
        "pr-shepherd"
    );
    assert_eq!(label("uv run ./bin/pytest -q"), "pytest");
    assert_eq!(label("bunx tsc"), "tsc");
    // A script run and a runner with no tool keep the runner's own label.
    assert_eq!(label("pnpm run test"), "pnpm run");
    assert_eq!(label("pnpm exec"), "pnpm");
    assert_eq!(label("npx ${TOOL}"), "npx");
}

#[test]
fn separates_harness_stops_and_status_exits_from_agent_failures() {
    let mut a = Analysis::default();
    let loc = Location::Line { line: 1 };
    a.identify("", "/tmp/eval-run/work", "");
    a.user();
    a.call("watch", "Bash", &json!({"command": "pr-shepherd 1"}), &loc);
    a.result("watch", "Exit code 12\n# PR #1 [TRIAGE]", true);
    a.call("again", "Bash", &json!({"command": "pr-shepherd 1"}), &loc);
    a.result("again", "# PR #1 [MERGED]", false);
    a.call(
        "fetch",
        "Bash",
        &json!({"command": "git fetch origin"}),
        &loc,
    );
    a.result(
        "fetch",
        "Exit code 128\nHost key verification failed.",
        true,
    );
    a.turn_failure(&loc, "You've hit your 5-hour limit · resets 5pm");
    a.turn_failure(&loc, "Internal server error");
    let session = a.finish("sample".into());
    assert!(session.temporary);
    let kinds: Vec<_> = session
        .patterns
        .keys()
        .map(|pattern| (pattern.kind.clone(), pattern.operations.clone()))
        .collect();
    assert_eq!(
        kinds,
        [
            (Kind::Sandbox, vec!["git fetch".to_owned()]),
            (
                Kind::ToolFailure,
                vec!["pr-shepherd".to_owned(), "exit 12".to_owned()]
            ),
            (Kind::TurnFailure, vec![]),
            (Kind::HarnessStop, vec![]),
            (
                Kind::Retry,
                vec!["pr-shepherd".to_owned(), "exit 12".to_owned()]
            ),
        ]
    );
}

#[test]
fn tags_tool_failures_with_an_exit_code_stored_only_as_a_field() {
    let mut a = Analysis::default();
    let loc = Location::Line { line: 1 };
    a.user();
    a.call("watch", "Bash", &json!({"command": "pr-shepherd 1"}), &loc);
    a.timed_result(
        "watch",
        "# PR #1 [TRIAGE]",
        true,
        None,
        &json!({"exit_code": 12}),
    );
    let session = a.finish("sample".into());
    let kinds: Vec<_> = session
        .patterns
        .keys()
        .map(|pattern| (pattern.kind.clone(), pattern.operations.clone()))
        .collect();
    assert_eq!(
        kinds,
        [(
            Kind::ToolFailure,
            vec!["pr-shepherd".to_owned(), "exit 12".to_owned()]
        )]
    );
}

#[test]
fn only_temporary_directories_mark_a_session() {
    assert!(temporary("/private/var/folders/x/T/run"));
    assert!(!temporary("/home/dev/project"));
    let mut a = Analysis::default();
    a.identify("", "/home/dev/project", "");
    assert!(!a.finish("sample".into()).temporary);
}

#[test]
fn exit_code_lines_inside_command_output_are_not_the_status() {
    assert_eq!(exit_code("Exit code 2\nboom"), Some(2));
    assert_eq!(exit_code("build log\nExit code 2\nretrying"), None);
    assert_eq!(exit_code("output\nProcess exited with code 3"), Some(3));
    assert!(classify_text("job.log:\nExit code 2", false, true, false) == Outcome::Success);
}

#[test]
fn escalation_requests_name_literal_and_templated_commands() {
    let requests = escalation_requests(
        r#"tools.exec_command({cmd: "printf \"a\\tb\"\t|\ntr\r x", sandbox_permissions: "require_escalated"});
tools.exec_command({cmd: `git -C ${dir} push`, sandbox_permissions: "require_escalated"});
tools.exec_command({cmd: `${command}`, sandbox_permissions: "require_escalated"});"#,
    );
    let requests: Vec<_> = requests
        .iter()
        .map(|request| (request.command.as_deref(), request.label.as_deref()))
        .collect();
    assert_eq!(
        requests,
        [
            (Some("printf \"a\\tb\"\t|\ntr\r x"), Some("printf")),
            // A template's text is not the command that ran, so it only names it.
            (None, Some("git push")),
            (None, None),
        ]
    );
}
