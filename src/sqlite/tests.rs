use super::*;

#[test]
fn a_devin_worker_reports_a_connection_failure() {
    let dir = tempfile::tempdir().unwrap();
    let mut connection = read_only(&dir.path().join("missing.db"));
    assert!(
        read_devin_session(
            &mut connection,
            DevinHead {
                id: "sample".into(),
                head: 0,
                cwd: String::new()
            }
        )
        .is_err()
    );
}

#[test]
fn a_devin_worker_uses_the_captured_head() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("sessions.db");
    Connection::open(&db)
        .unwrap()
        .execute_batch(include_str!("../../tests/fixtures/transcripts/devin.sql"))
        .unwrap();
    let mut connection = read_only(&db);
    let (session, skipped) = read_devin_session(
        &mut connection,
        DevinHead {
            id: "native-chain".into(),
            head: 2,
            cwd: String::new(),
        },
    )
    .unwrap();
    assert_eq!((session.calls, skipped), (1, 0));
    assert_eq!(
        session.patterns.keys().next().unwrap().operations,
        ["old_tool"]
    );
}
