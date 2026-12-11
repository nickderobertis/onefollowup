//! Domain exports also run in the crate's measured suite through the real binary.
#[path = "../../onefollowup-e2e/tests/isolated/mod.rs"]
mod isolated;

#[test]
fn domain_export_checks_guard_the_local_store() {
    use std::io::Write as _;
    use std::process::Stdio;

    for verdict in ["pass", "fail", "error"] {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        std::fs::create_dir_all(root.join("drafts-root/tasks")).unwrap();
        std::fs::create_dir(root.join("bin")).unwrap();
        std::fs::write(root.join("onefollowup.yaml"), "{}").unwrap();
        std::fs::write(
            root.join("onetaskgraph.yaml"),
            "sources:\n  drafts:\n    plugin: local-md\n    config:\n      root: drafts-root\n",
        )
        .unwrap();
        let tool = root.join("bin/oneharness");
        std::fs::write(
            &tool,
            format!(
                "#!/bin/sh\ncat > checked.json\necho '{{\"verdict\":\"{verdict}\"}}'\nexit {}\n",
                match verdict {
                    "pass" => 0,
                    "fail" => 1,
                    _ => 2,
                }
            ),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let mut command =
            isolated::command(env!("CARGO_BIN_EXE_onefollowup"), root, isolated::NOTHING);
        command
            .current_dir(root)
            .env("HOME", root)
            .env(
                "PATH",
                isolated::search_path(Some(&root.join("bin")), &["/usr/bin", "/bin"]),
            )
            .env("ONEHARNESS_DOMAIN", "synthetic-domain")
            .args([
                "draft",
                "--batch",
                "batch",
                "--title",
                "TITLE_CANARY",
                "--repository",
                "github.com/example/widgets",
                "--path",
                "PATH_CANARY",
                "--author",
                "node:AUTHOR_CANARY",
                "--stamp",
                "node=OVERRIDDEN_CANARY",
                "--stamp",
                "branch=BRANCH_CANARY",
                "--stamp",
                "head=HEAD_CANARY",
                "--stamp",
                "run_id=RUN_CANARY",
                "--stamp",
                "transcript=PRIVATE_CANARY",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Preserve only the coverage sink, so the measured child contributes its execution.
        if let Some(profile) = std::env::var_os("LLVM_PROFILE_FILE") {
            command.env("LLVM_PROFILE_FILE", profile);
        }
        let mut child = command.spawn().unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(b"BODY_CANARY")
            .unwrap();
        let output = child.wait_with_output().unwrap();
        let checked: serde_json::Value =
            serde_json::from_slice(&std::fs::read(root.join("checked.json")).unwrap()).unwrap();
        assert_eq!(
            checked,
            serde_json::json!({
                "title":"TITLE_CANARY", "text":"BODY_CANARY\n", "fields": {
                    "repository":"github.com/example/widgets", "run":"batch", "paths":["PATH_CANARY"],
                    "node":"AUTHOR_CANARY", "branch":"BRANCH_CANARY", "head":"HEAD_CANARY",
                    "run_id":"RUN_CANARY"
                }
            })
        );
        let files: Vec<_> = std::fs::read_dir(root.join("drafts-root/tasks"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        if verdict == "pass" {
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(files.len(), 1);
            let filed = std::fs::read_to_string(&files[0]).unwrap();
            assert!(filed.contains("AUTHOR_CANARY"));
            assert!(filed.contains("BODY_CANARY"));
            assert!(!filed.contains("PRIVATE_CANARY"));
            assert!(!filed.contains("OVERRIDDEN_CANARY"));
        } else {
            assert!(!output.status.success());
            assert!(files.is_empty());
            assert!(output.stdout.is_empty());
            assert_eq!(
                String::from_utf8(output.stderr).unwrap(),
                if verdict == "fail" {
                    "onefollowup: domain export verdict: fail\n"
                } else {
                    "onefollowup: domain export check errored\n"
                }
            );
        }
    }
}

/// Inside a sealed sandbox (`ONEHARNESS_DOMAIN` with `ONEPIPELINE_RELAY_SPOOL`), `draft` writes
/// nothing itself: it spools its arguments and standard input as one request, waits for the
/// host's answer, and relays only that answer's stderr and exit — never its stdout. A flag or
/// stamp outside what the relay carries is refused before anything is spooled.
#[test]
fn a_sandboxed_draft_is_relayed_through_the_spool() {
    use std::io::Write as _;
    use std::process::Stdio;

    let run = |root: &std::path::Path, args: &[&str]| {
        let spool = root.join("relay");
        let mut command = isolated::command(
            env!("CARGO_BIN_EXE_onefollowup"),
            root,
            [
                ("ONEHARNESS_DOMAIN", "synthetic-domain".as_ref()),
                ("ONEPIPELINE_RELAY_SPOOL", spool.as_os_str()),
            ],
        );
        command
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Preserve only the coverage sink, so the measured child contributes its execution.
        if let Some(profile) = std::env::var_os("LLVM_PROFILE_FILE") {
            command.env("LLVM_PROFILE_FILE", profile);
        }
        let mut child = command.spawn().unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(b"BODY_CANARY")
            .unwrap();
        child.wait_with_output().unwrap()
    };
    let spooled = |root: &std::path::Path| -> Vec<std::path::PathBuf> {
        std::fs::read_dir(root.join("relay/in"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect()
    };
    let draft = [
        "draft",
        "--title",
        "TITLE_CANARY",
        "--repository=github.com/example/widgets",
        "--path",
        "PATH_CANARY",
        "--stamp",
        "branch=BRANCH_CANARY",
    ];

    for exit in [0_u8, 1] {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().to_path_buf();
        for side in ["in", "out"] {
            std::fs::create_dir_all(root.join("relay").join(side)).unwrap();
        }
        let host = root.clone();
        let responder = std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            loop {
                assert!(
                    std::time::Instant::now() < deadline,
                    "the relay request never arrived"
                );
                let requests: Vec<_> = std::fs::read_dir(host.join("relay/in"))
                    .unwrap()
                    .map(|entry| entry.unwrap().path())
                    .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
                    .collect();
                if let Some(request) = requests.first() {
                    std::fs::write(
                        host.join("relay/out").join(request.file_name().unwrap()),
                        serde_json::json!({
                            "exit": exit,
                            "stdout": "PRIVATE_HOST_PATH",
                            "stderr": "relay verdict\n",
                        })
                        .to_string(),
                    )
                    .unwrap();
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        });
        let output = run(&root, &draft);
        responder.join().unwrap();
        assert_eq!(output.status.code(), Some(i32::from(exit)));
        assert!(output.stdout.is_empty(), "the host's stdout never crosses");
        assert_eq!(String::from_utf8(output.stderr).unwrap(), "relay verdict\n");
        let requests = spooled(&root);
        assert_eq!(requests.len(), 1, "{requests:?}");
        let request: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&requests[0]).unwrap()).unwrap();
        assert_eq!(
            request,
            serde_json::json!({
                "verb": "follow-up-draft",
                "args": &draft[1..],
                "stdin": "BODY_CANARY",
            })
        );
    }

    for refused in [
        &["draft", "--title", "T", "--batch", "b"][..],
        &["draft", "--stamp", "transcript=PRIVATE_CANARY"],
        &["draft", "--stamp", "no-equals"],
        &["draft", "--title"],
    ] {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        std::fs::create_dir_all(root.join("relay/in")).unwrap();
        let output = run(root, refused);
        assert_eq!(output.status.code(), Some(2), "{refused:?}");
        assert_eq!(
            String::from_utf8(output.stderr).unwrap(),
            "onefollowup: domain relay request refused or errored\n",
            "{refused:?}"
        );
        assert!(spooled(root).is_empty(), "{refused:?} spooled nothing");
    }
}
