//! Domain boundaries driven through the real binary and local-md store.
use crate::journey::front;
use crate::world::{REPOSITORY, World};
use serde_json::{Value, json};

fn world(exit: i32) -> World {
    let mut w = World::new(&[], "");
    w.variables
        .push(("ONEHARNESS_DOMAIN".into(), "synthetic-domain".into()));
    w.script("oneharness", &format!(
        "printf '%s\\n' \"$@\" >> argv\nprintf '%s' \"$ONEHARNESS_DOMAIN\" > domain\nenv > environment\ncat >> exported\necho '{{\"verdict\":\"{}\",\"checks\":[{{\"name\":\"CHECK_CANARY\",\"verdict\":\"fail\"}}]}}'\necho ERROR_CANARY >&2\nexit {exit}",
        if exit == 0 { "pass" } else { "fail" }
    ));
    w
}

/// `ONEPIPELINE_SEALED_CONFIG` unset, then empty: either leaves the export command as it was.
const UNSEALED: [Option<&str>; 2] = [None, Some("")];

fn with_sealed_config(mut w: World, sealed: Option<&str>) -> World {
    if let Some(value) = sealed {
        w.variables
            .push(("ONEPIPELINE_SEALED_CONFIG".into(), value.into()));
    }
    w
}

fn args(author: &str) -> Vec<&str> {
    vec![
        "draft",
        "--batch",
        "domain-batch",
        "--title",
        "TITLE_CANARY",
        "--repository",
        REPOSITORY,
        "--path",
        "PATH_CANARY",
        "--path",
        "PATH_TWO_CANARY",
        "--author",
        author,
        "--stamp",
        "node=NODE_STAMP_CANARY",
        "--stamp",
        "member=MEMBER_STAMP_CANARY",
        "--stamp",
        "branch=BRANCH_CANARY",
        "--stamp",
        "head=HEAD_CANARY",
        "--stamp",
        "run_id=RUN_CANARY",
        "--stamp",
        "cwd=CWD_CANARY",
        "--stamp",
        "transcript=TRANSCRIPT_CANARY",
        "--stamp",
        "session=SESSION_CANARY",
        "--stamp",
        "scratch=SCRATCH_CANARY",
    ]
}

fn run(w: &World, author: &str, body: &str) -> std::process::Output {
    let cwd = w.root.join("WORKING_DIRECTORY_CANARY");
    std::fs::create_dir_all(&cwd).unwrap();
    w.command_in(&cwd)
        .arg("--config")
        .arg(w.root.join("onefollowup.yaml"))
        .arg("--store")
        .arg(&w.root)
        .args(args(author))
        .write_stdin(body)
        .output()
        .unwrap()
}

fn assert_no_canary_files(root: &std::path::Path) {
    for entry in std::fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            assert_no_canary_files(&path);
        } else if !["oneharness", "exported", "environment"]
            .contains(&path.file_name().unwrap().to_str().unwrap())
        {
            let bytes = std::fs::read(&path).unwrap();
            assert!(
                !String::from_utf8_lossy(&bytes).contains("CANARY"),
                "{}",
                path.display()
            );
        }
    }
}

#[test]
fn domain_drafts_check_resolved_content_and_strip_domain_locations() {
    let canaries = regex::Regex::new(r"[A-Z_]+CANARY").unwrap();
    for ((author, key, value), sealed) in [
        ("node", "node", "NODE_STAMP_CANARY"),
        ("node:AUTHOR_CANARY", "node", "AUTHOR_CANARY"),
        ("monitor:AUTHOR_CANARY", "member", "AUTHOR_CANARY"),
        ("pacemaker:AUTHOR_CANARY", "member", "AUTHOR_CANARY"),
    ]
    .into_iter()
    .flat_map(|case| UNSEALED.map(|sealed| (case, sealed)))
    {
        let w = with_sealed_config(world(0), sealed);
        let output = run(&w, author, " BODY_CANARY \n");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let document: Value = serde_json::from_slice(
            &std::fs::read(w.root.join("WORKING_DIRECTORY_CANARY/exported")).unwrap(),
        )
        .unwrap();
        // oneharness's export input document: the draft is its only `content`.
        assert_eq!(document.as_object().unwrap().len(), 1, "{document}");
        let exported = document["content"].clone();
        let mut fields = json!({"repository":REPOSITORY,"paths":["PATH_CANARY","PATH_TWO_CANARY"],
            "branch":"BRANCH_CANARY","head":"HEAD_CANARY","run_id":"RUN_CANARY","run":"domain-batch"});
        fields[key] = json!(value);
        assert_eq!(
            exported,
            json!({"title":"TITLE_CANARY","text":"BODY_CANARY\n","fields":fields})
        );
        assert_eq!(
            std::fs::read_to_string(w.root.join("WORKING_DIRECTORY_CANARY/argv")).unwrap(),
            "domain\nexport\n--domain\nsynthetic-domain\n--kind\nfollow-up\n--live-history\n--input\n-\n--json\n"
        );
        assert_eq!(
            std::fs::read_to_string(w.root.join("WORKING_DIRECTORY_CANARY/domain")).unwrap(),
            "synthetic-domain"
        );
        let environment =
            std::fs::read_to_string(w.root.join("WORKING_DIRECTORY_CANARY/environment")).unwrap();
        assert!(
            environment
                .lines()
                .any(|line| line == "ONEHARNESS_DOMAIN=synthetic-domain")
        );
        let items = w.items("drafts");
        assert_eq!(items.len(), 1);
        let filed = &items[0].1;
        assert!(filed.contains(value));
        let metadata = front(filed);
        assert_eq!(metadata["title"], exported["title"]);
        assert_eq!(
            filed.split_once("\n---\n").unwrap().1.trim(),
            exported["text"].as_str().unwrap().trim()
        );
        for surface in [
            filed.as_str(),
            std::str::from_utf8(&output.stdout).unwrap(),
            std::str::from_utf8(&output.stderr).unwrap(),
        ] {
            for canary in canaries.find_iter(surface) {
                assert!(
                    exported.to_string().contains(canary.as_str()),
                    "unchecked canary: {}",
                    canary.as_str()
                );
            }
        }
        let record = &metadata["metadata"]["orchestrator.follow-up-draft"];
        let record: Value = if let Some(text) = record.as_str() {
            serde_json::from_str(text).unwrap()
        } else {
            record.clone()
        };
        assert_eq!(record["dispatch"]["cwd"], "");
        assert!(record["dispatch"]["session"].is_null());
        assert!(record["dispatch"]["scratch"].is_null());
        assert!(record["transcript"].is_null());
        assert_eq!(record["author"][key], value);
        for field in ["repository", "paths", "run", "run_id"] {
            assert_eq!(record[field], exported["fields"][field]);
        }
        for field in ["branch", "head"] {
            assert_eq!(record["dispatch"][field], exported["fields"][field]);
        }
        for canary in [
            "WORKING_DIRECTORY_CANARY",
            "CWD_CANARY",
            "TRANSCRIPT_CANARY",
            "SESSION_CANARY",
            "SCRATCH_CANARY",
            "MEMBER_STAMP_CANARY",
        ] {
            assert!(!filed.contains(canary), "{filed}");
            assert!(!String::from_utf8_lossy(&output.stdout).contains(canary));
            assert!(!String::from_utf8_lossy(&output.stderr).contains(canary));
        }
        if author != "node" {
            assert!(!filed.contains("NODE_STAMP_CANARY"));
        }
        for canary in [
            "TITLE_CANARY",
            "BODY_CANARY",
            "PATH_CANARY",
            "PATH_TWO_CANARY",
            "BRANCH_CANARY",
            "HEAD_CANARY",
            "RUN_CANARY",
            value,
        ] {
            assert!(filed.contains(canary), "{filed}");
            assert!(exported.to_string().contains(canary));
        }
    }
}

#[test]
fn domain_export_refusal_discloses_only_fixed_diagnostic() {
    for (exit, sealed) in [1, 2]
        .into_iter()
        .flat_map(|exit| UNSEALED.map(|s| (exit, s)))
    {
        let w = with_sealed_config(world(exit), sealed);
        let output = run(&w, "node:AUTHOR_CANARY", "BODY_CANARY");
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert_eq!(
            String::from_utf8(output.stderr).unwrap(),
            if exit == 1 {
                "onefollowup: domain export verdict: fail\n"
            } else {
                "onefollowup: domain export check errored\n"
            }
        );
        assert!(w.items("drafts").is_empty());
        assert!(!w.root.join("drafts-root/projects/domain-batch.md").exists());
        assert_no_canary_files(&w.root);
    }
}

#[test]
fn ordinary_drafts_keep_their_existing_stamps_without_export() {
    let mut w = world(0);
    w.variables.clear();
    let output = w.run(&args("node"), "BODY_CANARY");
    assert!(output.status.success());
    assert!(!w.root.join("exported").exists());
    let items = w.items("drafts");
    for canary in [
        "TRANSCRIPT_CANARY",
        "SESSION_CANARY",
        "SCRATCH_CANARY",
        "CWD_CANARY",
    ] {
        assert!(items[0].1.contains(canary));
    }
}

#[test]
fn domain_relay_spools_content_and_returns_only_stderr() {
    for exit in [0, 1] {
        let mut w = world(0);
        let spool = w.root.join("relay");
        std::fs::create_dir_all(spool.join("in")).unwrap();
        std::fs::create_dir_all(spool.join("out")).unwrap();
        w.variables.push((
            "ONEPIPELINE_RELAY_SPOOL".into(),
            spool.display().to_string(),
        ));
        let responder = std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
            loop {
                assert!(
                    std::time::Instant::now() < deadline,
                    "relay request never arrived"
                );
                let entries: Vec<_> = std::fs::read_dir(spool.join("in"))
                    .unwrap()
                    .map(|e| e.unwrap().path())
                    .filter(|p| p.extension().is_some_and(|s| s == "json"))
                    .collect();
                if let Some(path) = entries.first() {
                    std::fs::write(spool.join("out").join(path.file_name().unwrap()),
                        json!({"exit":exit,"stdout":"PRIVATE_HOST_PATH","stderr":"relay verdict\n"}).to_string()).unwrap();
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        });
        let content = [
            "draft",
            "--title",
            "TITLE_CANARY",
            "--repository",
            REPOSITORY,
            "--path",
            "PATH_CANARY",
            "--stamp",
            "branch=BRANCH_CANARY",
        ];
        let output = w
            .command_in(&w.root)
            .args(content)
            .write_stdin("BODY_CANARY")
            .timeout(std::time::Duration::from_secs(20))
            .output()
            .unwrap();
        responder.join().unwrap();
        assert_eq!(output.status.code(), Some(exit));
        assert!(output.stdout.is_empty());
        assert_eq!(output.stderr, b"relay verdict\n");
        assert!(!w.root.join("exported").exists());
        assert!(w.items("drafts").is_empty());
        let entries: Vec<_> = std::fs::read_dir(w.root.join("relay/in"))
            .unwrap()
            .collect();
        assert_eq!(entries.len(), 1);
        let request: Value =
            serde_json::from_slice(&std::fs::read(entries[0].as_ref().unwrap().path()).unwrap())
                .unwrap();
        assert_eq!(
            request,
            json!({"verb":"follow-up-draft","args":content[1..],"stdin":"BODY_CANARY"})
        );
        std::fs::remove_file(entries[0].as_ref().unwrap().path()).unwrap();
        for forbidden in [
            "--batch",
            "--author",
            "--stamp=node=X",
            "--stamp=member=X",
            "--stamp=run_id=X",
            "--stamp=transcript=X",
            "--stamp=session=X",
            "--stamp=scratch=X",
        ] {
            let mut call = content.to_vec();
            call.push(forbidden);
            if !forbidden.contains('=') {
                call.push("X");
            }
            let output = w.run(&call, "BODY_CANARY");
            assert_eq!(output.status.code(), Some(2));
            assert!(output.stdout.is_empty());
            assert_eq!(
                std::fs::read_dir(w.root.join("relay/in")).unwrap().count(),
                0
            );
        }
    }
}

/// The real `oneharness` CLI (`just setup-oneharness` installs the pinned release into
/// `target/oneharness`). Two configurations declare a domain of one name: the sealed one,
/// `ONEPIPELINE_SEALED_CONFIG`, whose `follow-up` check refuses content repeating a value
/// only its live area's seeded session history holds; and the one discovery finds in the
/// draft's working directory, whose check passes anything and leaves a mark. Each draft is
/// written inside a live area of the sealed domain. With the variable set, the sealed
/// domain screens it: a clean draft is filed and one repeating the history-only value is
/// refused and filed nowhere, and the discovered domain's check never runs. Unset, discovery
/// picks the other declaration, so the sealed domain's check never sees the draft.
#[cfg(target_os = "linux")]
#[test]
fn a_sealed_configuration_screens_drafts_through_its_own_domain() {
    use std::ffi::OsStr;

    let installed =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/oneharness/bin");
    let oneharness = installed.join("oneharness");
    assert!(
        oneharness.is_file(),
        "the pinned oneharness CLI is not at {}: run `just setup-oneharness`",
        installed.display()
    );
    let w = World::new(&[], "{}");
    let root = w.root.clone();
    let shell = |path: &std::path::Path| path.display().to_string();
    let script = |name: &str, body: String| {
        w.script(name, &body);
        root.join("bin").join(name)
    };
    let sealed = root.join("sealed/oneharness.toml");
    let launch = root.join("launch");
    std::fs::create_dir_all(sealed.parent().unwrap()).unwrap();
    std::fs::create_dir_all(&launch).unwrap();
    // The sealed domain's one follow-up check: record the request, decrypt every history id
    // it names, and refuse content repeating a `HISTORY_ONLY_` value that history holds.
    let check = script(
        "sealed-check",
        format!(
            r#"request=$(cat)
printf %s "$request" > '{root}/checked.json'
for id in $(printf %s "$request" | sed -n 's/.*"history_ids":\[\([^]]*\)\].*/\1/p' | tr -d '"' | tr ',' ' '); do
  '{oh}' history show --domain follow-up-test "$id" --config '{sealed}' --format json > '{root}/history.json' || exit 3
  for value in $(grep -o 'HISTORY_ONLY_[A-Z0-9_]*' '{root}/history.json' | sort -u); do
    printf %s "$request" | grep -q "$value" && exit 1
  done
done
exit 0"#,
            root = shell(&root),
            oh = shell(&oneharness),
            sealed = shell(&sealed),
        ),
    );
    let discovered_check = script(
        "discovered-check",
        format!(
            "cat > /dev/null\ntouch '{}/discovered-checked'\nexit 0",
            shell(&root)
        ),
    );
    // Only the paid provider is replaced: the variant's `bin` is oneharness's own
    // deterministic mock harness, so the sealed run, its history and the export are real.
    let mock = script(
        "mock-claude",
        format!(
            "ONEHARNESS_INTERNAL_MOCK_HARNESS=1 exec '{}' \"$@\"",
            shell(&oneharness)
        ),
    );
    let declaration = |name: &str, check: &std::path::Path| {
        format!(
            r#"harnesses = ["claude-code:api-key"]
history = true
history_dir = '{root}/{name}-history'
[domains.follow-up-test]
root = '{root}/{name}-domain'
key = {{ file = '{root}/{name}-key' }}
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
            root = shell(&root),
            check = shell(check),
            mock = shell(&mock),
        )
    };
    std::fs::write(&sealed, declaration("sealed", &check)).unwrap();
    std::fs::write(
        launch.join("oneharness.toml"),
        declaration("discovered", &discovered_check),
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
    let transcript = format!(
        "{{\"type\":\"system\",\"subtype\":\"init\",\"apiKeySource\":\"ANTHROPIC_API_KEY\",\"session_id\":\"s\"}}\n\
         {{\"type\":\"result\",\"result\":\"the session saw {secret}\",\"session_id\":\"s\"}}\n"
    );
    let mut environment = w.environment();
    environment.retain(|(key, _)| key != "PATH");
    environment.extend([
        (
            "PATH".to_owned(),
            crate::isolated::search_path(Some(&installed), &["/usr/bin", "/bin"]),
        ),
        // The mock provider's scripted Claude Code turn and the account it bills.
        ("MOCK_CLAUDE_VERSION".to_owned(), "2.1.337".to_owned()),
        (
            "MOCK_BILLING_ACCOUNT".to_owned(),
            r#"{"apiKeySource":"ANTHROPIC_API_KEY","apiProvider":"firstParty","tokenSource":"none"}"#
                .to_owned(),
        ),
        ("MOCK_STDOUT".to_owned(), transcript),
    ]);
    let run = |command: &[&OsStr]| {
        let output = crate::isolated::command(command[0], &root, environment.iter().cloned())
            .args(&command[1..])
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        let public = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        (output, public)
    };
    let (initialized, public) = run(&[
        oneharness.as_os_str(),
        OsStr::new("domain"),
        OsStr::new("init"),
        OsStr::new("follow-up-test"),
        OsStr::new("--config"),
        sealed.as_os_str(),
    ]);
    assert!(initialized.status.success(), "{public}");
    // Seed the sealed live area with one session, then draft from the launch checkout,
    // whose discovered configuration declares the other `follow-up-test`.
    let draft_in_live_area = |variable: &str, body: &str| {
        std::fs::write(root.join("body"), body).unwrap();
        let in_live_area = script(
            "in-live-area",
            format!(
                "cd \"$_ONEHARNESS_DOMAIN_LIVE/work\" || exit 90\n\
                 '{oh}' run --config '{sealed}' --prompt seed --timeout 30 --format json > /dev/null || exit 91\n\
                 cd '{launch}' || exit 92\n\
                 {variable} exec '{binary}' --config '{root}/onefollowup.yaml' --store '{root}' \
                 draft --batch batch --title TITLE_CANARY --repository {REPOSITORY} \
                 --author node:AUTHOR_CANARY < '{root}/body'",
                oh = shell(&oneharness),
                sealed = shell(&sealed),
                launch = shell(&launch),
                binary = shell(&crate::isolated::binary()),
                root = shell(&root),
            ),
        );
        let outcome = run(&[
            oneharness.as_os_str(),
            OsStr::new("domain"),
            OsStr::new("exec"),
            OsStr::new("follow-up-test"),
            OsStr::new("--config"),
            sealed.as_os_str(),
            OsStr::new("--"),
            in_live_area.as_os_str(),
        ]);
        let checked = std::fs::read(root.join("checked.json"))
            .ok()
            .map(|bytes| serde_json::from_slice::<Value>(&bytes).unwrap());
        let discovered = root.join("discovered-checked").exists();
        for name in ["checked.json", "history.json", "discovered-checked"] {
            let _absent = std::fs::remove_file(root.join(name));
        }
        (outcome, checked, discovered)
    };
    let sealed_variable = format!("ONEPIPELINE_SEALED_CONFIG='{}'", shell(&sealed));

    let ((clean, public), checked, discovered) =
        draft_in_live_area(&sealed_variable, "BODY_CANARY");
    assert!(clean.status.success(), "{public}");
    let checked = checked.expect("the sealed domain's check ran");
    assert_eq!(checked["content"]["text"], "BODY_CANARY\n");
    assert_eq!(
        checked["history_ids"].as_array().unwrap().len(),
        1,
        "{checked}"
    );
    assert!(!discovered, "the discovered domain's check never ran");
    let filed = w.items("drafts");
    assert_eq!(filed.len(), 1);
    assert!(filed[0].1.contains("BODY_CANARY"));
    std::fs::remove_file(root.join(format!("drafts-root/tasks/{}.md", filed[0].0))).unwrap();

    let ((refused, public), checked, discovered) =
        draft_in_live_area(&sealed_variable, &format!("this repeats {secret}"));
    assert_eq!(refused.status.code(), Some(1), "{public}");
    assert_eq!(
        String::from_utf8_lossy(&refused.stderr),
        "onefollowup: domain export verdict: fail\n"
    );
    let checked = checked.expect("the sealed domain's check ran");
    assert!(
        checked["content"]["text"]
            .as_str()
            .unwrap()
            .contains(&secret)
    );
    assert!(!discovered, "the discovered domain's check never ran");
    assert!(
        w.items("drafts").is_empty(),
        "the refused draft is filed nowhere"
    );

    // Unset, discovery from the launch checkout declares the domain instead.
    let ((_, public), checked, _) = draft_in_live_area("", &format!("this repeats {secret}"));
    assert!(
        checked.is_none(),
        "the sealed domain never saw it: {public}"
    );
}

/// A sealed configuration is appended to the export command as `--config <path>`.
#[test]
fn a_sealed_configuration_is_named_to_the_export_command() {
    let sealed = with_sealed_config(world(0), Some("/sealed/member/oneharness.toml"));
    let output = run(&sealed, "node", "BODY_CANARY");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        std::fs::read_to_string(sealed.root.join("WORKING_DIRECTORY_CANARY/argv"))
            .unwrap()
            .ends_with("--json\n--config\n/sealed/member/oneharness.toml\n")
    );
    assert_eq!(sealed.items("drafts").len(), 1);
}

/// A domain's export check reads a draft's title, body and fields alone, so a draft from a
/// confidentiality domain refuses `--asset` before that check runs and files nothing: an
/// image it carried would leave the domain unchecked. Without the asset it is filed.
#[test]
fn a_domain_draft_refuses_an_asset_and_files_nothing() {
    let w = world(0);
    let image = w.root.join("WORKING_DIRECTORY_CANARY/shot.png");
    std::fs::create_dir_all(image.parent().unwrap()).unwrap();
    std::fs::write(&image, b"\x89PNG\r\n\x1a\nASSET_CANARY").unwrap();
    let output = w
        .command_in(image.parent().unwrap())
        .arg("--config")
        .arg(w.root.join("onefollowup.yaml"))
        .arg("--store")
        .arg(&w.root)
        .args(args("node"))
        .arg("--asset")
        .arg(&image)
        .write_stdin("BODY_CANARY ![shot](./shot.png)\n")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "onefollowup: a draft from a confidentiality domain carries no file: the domain's export check reads its title, body and fields alone; nothing was written\nnext: draft it without --asset\n"
    );
    assert!(
        !w.root.join("WORKING_DIRECTORY_CANARY/exported").exists(),
        "the export check never ran"
    );
    assert!(w.items("drafts").is_empty());
    assert!(!w.root.join("drafts-root/projects/domain-batch.md").exists());

    let output = run(&w, "node", "BODY_CANARY\n");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(w.items("drafts").len(), 1);
}
