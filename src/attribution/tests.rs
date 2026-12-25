use super::*;

#[test]
fn normalizes_repository_remotes_without_emitting_user_information() {
    for url in [
        "https://example-token@github.com/Example/Project.git",
        "git@github.com:Example/Project.git",
        "ssh://git@github.com:2222/Example/Project.git",
    ] {
        assert_eq!(
            remote_name(url).as_deref(),
            Some("github.com/example/project")
        );
    }
    assert_eq!(
        remote_name("https://git.example.com/Dept/Sub/Project.git").as_deref(),
        Some("git.example.com/Dept/Sub/Project")
    );
    for malformed in [
        "relative.git",
        "file://git.example.com/team/repo",
        "https://github.com/team/../repo",
        "https://github.com/team/repo?token=example",
    ] {
        assert!(remote_name(malformed).is_none());
    }
}

#[test]
fn resolves_linked_worktree_metadata_and_missing_checkouts() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("base/.git/worktrees/secondary")).unwrap();
    fs::create_dir_all(root.join("secondary/subdir")).unwrap();
    fs::write(root.join("base/.git/config"), "[core]\n\tbare = false\n[remote \"other\"]\n url = https://github.com/wrong/repo\n[remote \"origin\"]\n url = https://github.com/example/repo.git\n").unwrap();
    fs::write(
        root.join("base/.git/worktrees/secondary/commondir"),
        "../..\n",
    )
    .unwrap();
    fs::write(
        root.join("secondary/.git"),
        "gitdir: ../base/.git/worktrees/secondary\n",
    )
    .unwrap();
    assert_eq!(
        checkout_repository(&root.join("secondary/subdir")).as_deref(),
        Some("github.com/example/repo")
    );
    assert_eq!(
        checkout_repository(&root.join("base")).as_deref(),
        Some("github.com/example/repo")
    );
    // A worktree deleted from inside its checkout.
    assert_eq!(
        checkout_repository(&root.join("base/.claude/worktrees/gone")).as_deref(),
        Some("github.com/example/repo")
    );
    // Another deleted directory could have been its own checkout.
    assert!(checkout_repository(&root.join("base/missing")).is_none());
    assert!(checkout_repository(root).is_none());
}

#[test]
fn grok_project_must_decode_to_an_absolute_working_directory() {
    assert_eq!(
        grok_working_directory(Path::new(
            "/source/sessions/%2Fhome%2FExample%20Project/id/chat_history.jsonl"
        ))
        .as_deref(),
        Some("/home/Example Project")
    );
    assert!(
        grok_working_directory(Path::new("/source/sessions/%XY/id/chat_history.jsonl")).is_none()
    );
    assert!(
        grok_working_directory(Path::new("/source/sessions/relative/id/chat_history.jsonl"))
            .is_none()
    );
}

#[test]
fn checkout_requires_a_real_absolute_path_and_an_origin_remote() {
    let dir = tempfile::tempdir().unwrap();
    let git = dir.path().join(".git");
    fs::create_dir(&git).unwrap();
    fs::write(
        git.join("config"),
        "[remote \"fork\"]\n url=https://github.com/example/other\n",
    )
    .unwrap();
    assert!(checkout_repository(Path::new(".")).is_none());
    assert!(checkout_repository(dir.path()).is_none());

    fs::write(
        git.join("config"),
        "[remote \"origin\"]\n url=https://github.com/example/other\n",
    )
    .unwrap();
    fs::create_dir(git.join("commondir")).unwrap();
    assert!(checkout_repository(dir.path()).is_none());
}
