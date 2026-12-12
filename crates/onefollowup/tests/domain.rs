//! Domain exports also run in the crate's measured suite through the real binary.
#[path = "../../onefollowup-e2e/tests/isolated/mod.rs"]
mod isolated;

use std::ffi::OsStr;

/// The real `oneharness` CLI (`just setup-oneharness` installs the pinned release into
/// `target/oneharness`), run against a test domain declared here: a draft written inside the
/// domain's live area (`oneharness domain exec`) is checked by the domain's `follow-up` export
/// before anything is filed. A clean draft passes and is filed exactly as checked; a draft
/// carrying the value the domain's check refuses files nothing and reports only the verdict
/// line; an export that errors (here: `--live-history` outside any live area) is reported as
/// an error, not a refusal, and files nothing.
#[cfg(target_os = "linux")]
#[test]
fn the_real_domain_export_guards_the_local_store() {
    use std::io::Write as _;
    use std::os::unix::fs::PermissionsExt as _;
    use std::process::Stdio;

    let installed =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/oneharness/bin");
    assert!(
        installed.join("oneharness").is_file(),
        "the pinned oneharness CLI is not at {}: run `just setup-oneharness`",
        installed.display()
    );
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::create_dir_all(root.join("drafts-root/tasks")).unwrap();
    std::fs::write(root.join("onefollowup.yaml"), "{}").unwrap();
    std::fs::write(
        root.join("onetaskgraph.yaml"),
        "sources:\n  drafts:\n    plugin: local-md\n    config:\n      root: drafts-root\n",
    )
    .unwrap();
    // The domain's one follow-up check: record the request, refuse the refused value.
    let check = root.join("check.sh");
    std::fs::write(
        &check,
        format!(
            "#!/bin/sh\ncat > '{0}/checked.json'\n! grep -q REFUSED_CANARY '{0}/checked.json'\n",
            root.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&check, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(
        root.join("oneharness.toml"),
        format!(
            "[domains.follow-up-test]\nroot = \"{0}/domain\"\nkey = {{ file = \"{0}/key\" }}\n\n\
             [[domains.follow-up-test.export.follow-up]]\nname = \"canary\"\ncommand = [\"{1}\"]\n",
            root.display(),
            check.display()
        ),
    )
    .unwrap();
    let binary = OsStr::new(env!("CARGO_BIN_EXE_onefollowup"));
    let search_path = isolated::search_path(Some(&installed), &["/usr/bin", "/bin"]);
    // Only a draft run outside the live area names the domain itself.
    let run = |program: &OsStr, args: &[&OsStr], body: &str| {
        let domain: &[(&str, &str)] = if program == binary {
            &[("ONEHARNESS_DOMAIN", "follow-up-test")]
        } else {
            &[]
        };
        let mut command = isolated::command(program, root, domain.iter().copied());
        command
            .current_dir(root)
            .env("HOME", root)
            .env("PATH", &search_path)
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
            .write_all(body.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    };
    let initialized = run(
        installed.join("oneharness").as_os_str(),
        &["domain", "init", "follow-up-test"].map(OsStr::new),
        "",
    );
    assert!(
        initialized.status.success(),
        "{}",
        String::from_utf8_lossy(&initialized.stderr)
    );
    let draft: Vec<&OsStr> = [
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
    ]
    .map(OsStr::new)
    .to_vec();
    let mut in_live_area: Vec<&OsStr> = ["domain", "exec", "follow-up-test", "--"]
        .map(OsStr::new)
        .to_vec();
    in_live_area.push(binary);
    in_live_area.extend(&draft);
    let filed = || -> Vec<std::path::PathBuf> {
        std::fs::read_dir(root.join("drafts-root/tasks"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect()
    };
    let oneharness = installed.join("oneharness");

    let clean = run(oneharness.as_os_str(), &in_live_area, "BODY_CANARY");
    assert!(
        clean.status.success(),
        "{}",
        String::from_utf8_lossy(&clean.stderr)
    );
    let checked: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("checked.json")).unwrap()).unwrap();
    assert_eq!(
        checked["content"],
        serde_json::json!({
            "title":"TITLE_CANARY", "text":"BODY_CANARY\n", "fields": {
                "repository":"github.com/example/widgets", "run":"batch", "paths":["PATH_CANARY"],
                "node":"AUTHOR_CANARY", "branch":"BRANCH_CANARY", "head":"HEAD_CANARY",
                "run_id":"RUN_CANARY"
            }
        })
    );
    assert_eq!(checked["kind"], "follow-up");
    assert!(checked["history_ids"].is_array(), "{checked}");
    let files = filed();
    assert_eq!(files.len(), 1);
    let record = std::fs::read_to_string(&files[0]).unwrap();
    assert!(record.contains("AUTHOR_CANARY"));
    assert!(record.contains("BODY_CANARY"));
    assert!(!record.contains("PRIVATE_CANARY"));
    assert!(!record.contains("OVERRIDDEN_CANARY"));
    std::fs::remove_file(&files[0]).unwrap();
    std::fs::remove_file(root.join("checked.json")).unwrap();

    let refused = run(oneharness.as_os_str(), &in_live_area, "REFUSED_CANARY");
    assert_eq!(refused.status.code(), Some(1));
    assert!(refused.stdout.is_empty());
    assert_eq!(
        String::from_utf8(refused.stderr).unwrap(),
        "onefollowup: domain export verdict: fail\n"
    );
    assert!(root.join("checked.json").is_file(), "the check ran");
    assert!(filed().is_empty());
    std::fs::remove_file(root.join("checked.json")).unwrap();

    // Outside any live area the real export refuses `--live-history` with exit 2.
    let errored = run(binary, &draft, "BODY_CANARY");
    assert_eq!(errored.status.code(), Some(1));
    assert!(errored.stdout.is_empty());
    assert_eq!(
        String::from_utf8(errored.stderr).unwrap(),
        "onefollowup: domain export check errored\n"
    );
    assert!(!root.join("checked.json").exists(), "no check ran");
    assert!(filed().is_empty());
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
        // A refused request exits before reading its standard input, closing the pipe.
        match child.stdin.take().unwrap().write_all(b"BODY_CANARY") {
            Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => {}
            written => written.unwrap(),
        }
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
