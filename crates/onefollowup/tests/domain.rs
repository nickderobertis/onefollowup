//! Domain exports also run in the crate's measured suite through the real binary.
#[path = "../../onefollowup-e2e/tests/isolated/mod.rs"]
mod isolated;

/// The real `oneharness` CLI (`just setup-oneharness` installs the pinned release into
/// `target/oneharness`), run against a test domain declared here. Each draft is written
/// inside a live area of the domain (`oneharness domain exec`) in which a sealed session
/// was first recorded holding a value nothing else holds. The domain's `follow-up` check
/// knows no value of its own: it decrypts each history id the export hands it and refuses
/// content repeating that history. So a clean draft passes and is filed exactly as
/// checked; a draft repeating the history-only value is refused, files nothing and reports
/// only the verdict line; no history id reaches a filed draft or onefollowup's output; and
/// an export that errors (`--live-history` outside any live area) is reported as an error,
/// not a refusal, and files nothing.
#[cfg(target_os = "linux")]
#[test]
fn the_real_domain_export_guards_the_local_store() {
    use std::ffi::OsStr;
    use std::os::unix::fs::PermissionsExt as _;
    use std::process::Stdio;

    let installed =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/oneharness/bin");
    let oneharness = installed.join("oneharness");
    assert!(
        oneharness.is_file(),
        "the pinned oneharness CLI is not at {}: run `just setup-oneharness`",
        installed.display()
    );
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let script = |name: &str, body: String| {
        let path = root.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    };
    std::fs::create_dir_all(root.join("drafts-root/tasks")).unwrap();
    std::fs::write(root.join("onefollowup.yaml"), "{}").unwrap();
    std::fs::write(
        root.join("onetaskgraph.yaml"),
        "sources:\n  drafts:\n    plugin: local-md\n    config:\n      root: drafts-root\n",
    )
    .unwrap();
    let config = root.join("oneharness.toml");
    // The domain's one follow-up check: record the request, decrypt every history id it
    // names, and refuse content repeating a `HISTORY_ONLY_` value that history holds.
    let check = script(
        "check",
        format!(
            r#"request=$(cat)
printf %s "$request" > '{root}/checked.json'
for id in $(printf %s "$request" | sed -n 's/.*"history_ids":\[\([^]]*\)\].*/\1/p' | tr -d '"' | tr ',' ' '); do
  '{oh}' history show --domain follow-up-test "$id" --config '{config}' --format json > '{root}/history.json' || exit 3
  for value in $(grep -o 'HISTORY_ONLY_[A-Z0-9_]*' '{root}/history.json' | sort -u); do
    echo "$id" >> '{root}/history-read'
    printf %s "$request" | grep -q "$value" && exit 1
  done
done
exit 0"#,
            root = root.display(),
            oh = oneharness.display(),
            config = config.display(),
        ),
    );
    // Only the paid provider is replaced: the variant's `bin` is oneharness's own
    // deterministic mock harness, so the sealed run, its history and the export are real.
    let mock = script(
        "mock-claude",
        format!(
            "ONEHARNESS_INTERNAL_MOCK_HARNESS=1 exec '{}' \"$@\"",
            oneharness.display()
        ),
    );
    std::fs::write(
        &config,
        format!(
            r#"harnesses = ["claude-code:api-key"]
history = true
history_dir = '{root}/history'
[domains.follow-up-test]
root = '{root}/domain'
key = {{ file = '{root}/key' }}
billing = "api-key"
[[domains.follow-up-test.export.follow-up]]
name = "history"
command = ['{check}']
[harness.claude-code.variant.api-key]
bin = '{mock}'
billing = "api-key"
cleared_domains = ["follow-up-test"]
env = {{ ANTHROPIC_API_KEY = "test-key" }}
"#,
            root = root.display(),
            check = check.display(),
            mock = mock.display(),
        ),
    )
    .unwrap();
    // A value only the sealed session holds, fresh each run.
    let secret = format!(
        "HISTORY_ONLY_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let binary = std::path::Path::new(env!("CARGO_BIN_EXE_onefollowup"));
    let draft = format!(
        "'{binary}' draft --batch batch --title TITLE_CANARY \
         --repository github.com/example/widgets --path PATH_CANARY --author node:AUTHOR_CANARY \
         --stamp node=OVERRIDDEN_CANARY --stamp branch=BRANCH_CANARY --stamp head=HEAD_CANARY \
         --stamp run_id=RUN_CANARY --stamp transcript=PRIVATE_CANARY < '{root}/body'",
        binary = binary.display(),
        root = root.display(),
    );
    // Seed the live area with one sealed session, then draft from the test's root.
    let in_live_area = script(
        "in-live-area",
        format!(
            "cd \"$_ONEHARNESS_DOMAIN_LIVE/work\" || exit 90\n\
             '{oh}' run --config '{config}' --prompt seed --timeout 30 --format json > /dev/null || exit 91\n\
             cd '{root}' || exit 92\n\
             exec {draft}",
            oh = oneharness.display(),
            config = config.display(),
            root = root.display(),
        ),
    );
    let outside = script("outside", format!("exec {draft}"));
    let search_path = isolated::search_path(Some(&installed), &["/usr/bin", "/bin"]);
    let transcript = format!(
        "{{\"type\":\"system\",\"subtype\":\"init\",\"apiKeySource\":\"ANTHROPIC_API_KEY\",\"session_id\":\"s\"}}\n\
         {{\"type\":\"result\",\"result\":\"the session saw {secret}\",\"session_id\":\"s\"}}\n"
    );
    let run = |command: &[&OsStr], body: &str, domain: &[(&str, &str)]| {
        std::fs::write(root.join("body"), body).unwrap();
        let mut child = isolated::command(command[0], root, domain.iter().copied());
        child
            .args(&command[1..])
            .env("HOME", root)
            .env("PATH", &search_path)
            // The mock provider's scripted Claude Code turn and the account it bills.
            .env("MOCK_CLAUDE_VERSION", "2.1.337")
            .env(
                "MOCK_BILLING_ACCOUNT",
                r#"{"apiKeySource":"ANTHROPIC_API_KEY","apiProvider":"firstParty","tokenSource":"none"}"#,
            )
            .env("MOCK_STDOUT", &transcript)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Preserve only the coverage sink, so the measured child contributes its execution.
        if let Some(profile) = std::env::var_os("LLVM_PROFILE_FILE") {
            child.env("LLVM_PROFILE_FILE", profile);
        }
        child.output().unwrap()
    };
    let initialized = run(
        &[
            oneharness.as_os_str(),
            OsStr::new("domain"),
            OsStr::new("init"),
            OsStr::new("follow-up-test"),
        ],
        "",
        &[],
    );
    assert!(
        initialized.status.success(),
        "{}",
        String::from_utf8_lossy(&initialized.stderr)
    );
    let exec = [
        oneharness.as_os_str(),
        OsStr::new("domain"),
        OsStr::new("exec"),
        OsStr::new("follow-up-test"),
        OsStr::new("--"),
        in_live_area.as_os_str(),
    ];
    let filed = || -> Vec<std::path::PathBuf> {
        std::fs::read_dir(root.join("drafts-root/tasks"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect()
    };
    // The request the check read, and the history ids it decrypted, cleared for the next.
    let take_checked = || {
        let checked: serde_json::Value =
            serde_json::from_slice(&std::fs::read(root.join("checked.json")).unwrap()).unwrap();
        let read = std::fs::read_to_string(root.join("history-read")).unwrap_or_default();
        for name in ["checked.json", "history-read", "history.json"] {
            let _absent = std::fs::remove_file(root.join(name));
        }
        (checked, read)
    };
    let public = |output: &std::process::Output| {
        format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    };

    let clean = run(&exec, "BODY_CANARY", &[]);
    assert!(clean.status.success(), "{}", public(&clean));
    let (checked, read) = take_checked();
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
    let ids: Vec<&str> = checked["history_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_str().unwrap())
        .collect();
    assert_eq!(ids.len(), 1, "the seeded session's id: {checked}");
    assert_eq!(
        read.lines().collect::<Vec<_>>(),
        ids,
        "the check decrypted it"
    );
    let files = filed();
    assert_eq!(files.len(), 1);
    let record = std::fs::read_to_string(&files[0]).unwrap();
    assert!(record.contains("AUTHOR_CANARY"));
    assert!(record.contains("BODY_CANARY"));
    assert!(!record.contains("PRIVATE_CANARY"));
    assert!(!record.contains("OVERRIDDEN_CANARY"));
    assert!(!record.contains(ids[0]), "no history id is filed");
    assert!(!public(&clean).contains(ids[0]), "no history id is printed");
    std::fs::remove_file(&files[0]).unwrap();

    let refused = run(&exec, &format!("this repeats {secret}"), &[]);
    let (checked, read) = take_checked();
    let id = checked["history_ids"][0].as_str().unwrap().to_owned();
    assert_eq!(read.lines().collect::<Vec<_>>(), [id.as_str()]);
    assert!(
        checked["content"]["text"]
            .as_str()
            .unwrap()
            .contains(&secret),
        "the whole draft reached the check"
    );
    assert_eq!(refused.status.code(), Some(1), "{}", public(&refused));
    assert!(refused.stdout.is_empty());
    assert_eq!(
        String::from_utf8(refused.stderr).unwrap(),
        "onefollowup: domain export verdict: fail\n"
    );
    assert!(filed().is_empty());

    let errored = run(
        &[outside.as_os_str()],
        "BODY_CANARY",
        &[("ONEHARNESS_DOMAIN", "follow-up-test")],
    );
    assert_eq!(errored.status.code(), Some(1), "{}", public(&errored));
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
                    // Publish the answer atomically, as a real host must: the CLI polls
                    // for it, and a plain write can be read empty (or locked, on Windows).
                    let staged = host.join("relay/out/.answer.tmp");
                    std::fs::write(
                        &staged,
                        serde_json::json!({
                            "exit": exit,
                            "stdout": "PRIVATE_HOST_PATH",
                            "stderr": "relay verdict\n",
                        })
                        .to_string(),
                    )
                    .unwrap();
                    std::fs::rename(
                        &staged,
                        host.join("relay/out").join(request.file_name().unwrap()),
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
