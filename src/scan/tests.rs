use super::*;

#[test]
fn identifies_supported_native_layouts() {
    for (source, expected) in [
        (
            "/home/example/.local/share/devin/cli/sessions.db",
            Harness::Devin,
        ),
        (
            "/home/example/.gemini/antigravity-cli/conversations/one.db",
            Harness::Agy,
        ),
        (
            "/home/example/.gemini/antigravity-cli/conversations/one.pb",
            Harness::Agy,
        ),
    ] {
        assert_eq!(auto_format(Path::new(source)).unwrap().harness(), expected);
    }
    for (source, harness) in [
        (
            "/home/example/.grok/sessions/seed/chat_history.jsonl",
            Harness::Grok,
        ),
        (
            "/home/example/.claude/projects/seed/log.jsonl",
            Harness::Claude,
        ),
        (
            "/home/example/.codex/sessions/rollout-seed.jsonl",
            Harness::Codex,
        ),
        ("/home/example/transcripts/export.json", Harness::Devin),
    ] {
        assert_eq!(auto_format(Path::new(source)).unwrap().harness(), harness);
    }
    assert!(auto_format(Path::new("/home/example/.config/auth.json")).is_none());
}

#[test]
fn a_changed_source_loses_its_checkpoint() {
    let before = Stamp {
        bytes: 10,
        modified_seconds: 1,
        modified_nanos: 0,
        #[cfg(unix)]
        device: 1,
        #[cfg(unix)]
        inode: 1,
        #[cfg(unix)]
        changed_seconds: 1,
        #[cfg(unix)]
        changed_nanos: 0,
    };
    let changed = Stamp {
        bytes: 11,
        ..before.clone()
    };
    assert_eq!(
        verified_stamps(vec![Some(before.clone())], vec![Some(before.clone())]).len(),
        1
    );
    assert!(verified_stamps(vec![Some(before)], vec![Some(changed)]).is_empty());
}

#[cfg(unix)]
#[test]
fn surfaces_metadata_errors_instead_of_treating_them_as_removals() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("loop");
    std::os::unix::fs::symlink(&path, &path).unwrap();
    assert!(stamp(&path).is_err());
    assert!(stamp(dir.path()).unwrap().is_some());
}

#[test]
fn records_walk_failures_with_the_affected_path() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing");
    let entry = WalkDir::new(&missing).into_iter().next().unwrap();
    let mut discovery = Discovery::default();
    discovery.consider_entry(entry, None, dir.path());
    assert!(discovery.issues.contains_key(&missing));
    assert!(discovery.inputs.is_empty());
}

#[cfg(unix)]
#[test]
fn recognizes_missing_and_non_utf8_filename_components() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    for path in [
        Path::new("/"),
        Path::new("/session"),
        Path::new(OsStr::from_bytes(b"/non-utf-8-\xff.jsonl")),
        Path::new(OsStr::from_bytes(b"/session.\xff")),
    ] {
        assert!(auto_format(path).is_none());
        assert!(file_format(path, Harness::Claude).is_none());
    }
}

#[test]
fn timestamps_from_before_epoch_are_reported() {
    let file = tempfile::NamedTempFile::new().unwrap();
    let earlier = UNIX_EPOCH - std::time::Duration::from_secs(30);
    file.as_file()
        .set_times(fs::FileTimes::new().set_modified(earlier))
        .unwrap();
    assert!(stamp(file.path()).is_err());
}

#[test]
fn explicit_format_finds_native_files_and_ignores_indexes() {
    for (name, expected) in [
        ("x.jsonl", Harness::Claude),
        ("x.jsonl", Harness::Codex),
        ("chat_history.jsonl", Harness::Grok),
        ("trajectory.db", Harness::Agy),
        ("trajectory.pb", Harness::Agy),
        ("sessions.db", Harness::Devin),
        ("export.json", Harness::Devin),
    ] {
        assert_eq!(
            file_format(Path::new(name), expected).unwrap().harness(),
            expected
        );
    }
    assert!(file_format(Path::new("history.jsonl"), Harness::Claude).is_none());
    assert!(file_format(Path::new("session_index.jsonl"), Harness::Codex).is_none());
}

#[test]
fn walking_keeps_recognized_files_and_ignores_directories_and_other_files() {
    let dir = tempfile::tempdir().unwrap();
    let projects = dir.path().join("projects");
    fs::create_dir(&projects).unwrap();
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/projects/empty.jsonl"),
        projects.join("trace.jsonl"),
    )
    .unwrap();
    fs::write(projects.join("README"), b"notes").unwrap();
    let mut discovery = Discovery::default();
    for entry in WalkDir::new(dir.path()) {
        discovery.consider_entry(entry, None, dir.path());
    }
    for entry in WalkDir::new(dir.path()) {
        discovery.consider_entry(entry, Some(Harness::Claude), dir.path());
    }
    assert_eq!(discovery.inputs.len(), 1);
    assert!(discovery.inputs.contains_key(&projects.join("trace.jsonl")));
}
