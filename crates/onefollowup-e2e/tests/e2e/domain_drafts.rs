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
    for (author, key, value) in [
        ("node", "node", "NODE_STAMP_CANARY"),
        ("node:AUTHOR_CANARY", "node", "AUTHOR_CANARY"),
        ("monitor:AUTHOR_CANARY", "member", "AUTHOR_CANARY"),
        ("pacemaker:AUTHOR_CANARY", "member", "AUTHOR_CANARY"),
    ] {
        let w = world(0);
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
    for exit in [1, 2] {
        let w = world(exit);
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
