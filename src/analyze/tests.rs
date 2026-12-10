use super::*;
use serde_json::json;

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
        classify(
            "Process exited with code 0\nunknown option in manual",
            false,
            true,
            false
        ) == Outcome::Success
    );
    assert!(classify("exit: 1", false, true, true) == Outcome::Ignored);
    assert!(classify("exit: 2", false, true, true) == Outcome::Failure(Kind::ToolFailure));
    assert!(
        classify("file does not exist", true, false, false) == Outcome::Failure(Kind::MissingInput)
    );
    assert!(
        classify("Operation not permitted", false, true, false) == Outcome::Failure(Kind::Sandbox)
    );
    assert!(classify("Operation not permitted", false, false, false) == Outcome::Success);
    assert!(
        classify("shell: command not found: missing", true, false, false)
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
