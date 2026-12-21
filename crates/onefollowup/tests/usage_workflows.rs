//! Every workflow job handed a personal token records its GitHub calls.
//!
//! A job whose steps reference a secret holding a token of the account — any `secrets.*` but
//! the job's own `GITHUB_TOKEN` and the non-GitHub credentials [`NOT_GITHUB`] names — runs
//! `nickderobertis/onevcs/actions/github-usage` as its first step, so every later `gh`, onevcs
//! or onetaskgraph call is recorded into the job's store; unless [`NO_RECORDED_CALLER`] names
//! it as a job that calls GitHub through none of them, with the caller it runs instead. No
//! other job runs the action.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::Value;

/// The action, up to its ref.
const ACTION: &str = "nickderobertis/onevcs/actions/github-usage@";

/// Secrets that hold no GitHub token: a registry's, a model provider's.
const NOT_GITHUB: &[&str] = &[
    "CARGO_REGISTRY_TOKEN",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "NPM_TOKEN",
    "OPENAI_API_KEY",
    "PYPI_TOKEN",
];

/// `(workflow file, job, the GitHub caller it runs)` for each job handed a personal token
/// that calls GitHub through none of gh, onevcs and onetaskgraph — release-plz's own client,
/// `actions/github-script` and the like — which the action would record nothing of.
const NO_RECORDED_CALLER: &[(&str, &str, &str)] = &[];

/// The secrets `text` references.
fn secrets(text: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut rest = text;
    while let Some(at) = rest.find("secrets.") {
        rest = &rest[at + "secrets.".len()..];
        let name: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        if !name.is_empty() {
            found.insert(name);
        }
    }
    found
}

fn uses(step: &Value) -> &str {
    step.get("uses").and_then(Value::as_str).unwrap_or_default()
}

/// What is wrong with the workflow `file`, whose text is `text`.
fn findings(file: &str, text: &str) -> Vec<String> {
    let workflow: Value = match serde_saphyr::from_str(text) {
        Ok(workflow) => workflow,
        Err(error) => return vec![format!("{file} does not read as YAML: {error}")],
    };
    // A workflow's own `env` is every job's.
    let inherited = secrets(
        &workflow
            .get("env")
            .map(Value::to_string)
            .unwrap_or_default(),
    );
    let mut found = Vec::new();
    let jobs = workflow
        .get("jobs")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    for (job, body) in &jobs {
        let mut handed = secrets(&body.to_string());
        handed.extend(inherited.iter().cloned());
        let personal: Vec<&String> = handed
            .iter()
            .filter(|name| *name != "GITHUB_TOKEN" && !NOT_GITHUB.contains(&name.as_str()))
            .collect();
        let steps = body
            .get("steps")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let first = steps.first().map(uses).unwrap_or_default();
        let anywhere = steps.iter().any(|step| uses(step).starts_with(ACTION));
        let exempt = NO_RECORDED_CALLER
            .iter()
            .any(|(at, name, _)| *at == file && name == job);
        if personal.is_empty() {
            if anywhere {
                found.push(format!(
                    "{file} job `{job}` runs the usage action but is handed no personal token"
                ));
            }
        } else if exempt {
            if anywhere {
                found.push(format!(
                    "{file} job `{job}` runs the usage action, yet NO_RECORDED_CALLER says it makes no call it records"
                ));
            }
        } else if !first.starts_with(ACTION) {
            found.push(format!(
                "{file} job `{job}` is handed {personal:?} but its first step is not {ACTION}…; \
                 add the action first, or name the job in NO_RECORDED_CALLER with the GitHub \
                 caller it runs if it calls GitHub through none of gh, onevcs and onetaskgraph"
            ));
        }
    }
    found
}

fn workflows() -> Vec<(String, String)> {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows");
    let mut all: Vec<(String, String)> = std::fs::read_dir(&directory)
        .expect("the workflows directory")
        .map(|entry| entry.expect("an entry").path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "yml" || extension == "yaml")
        })
        .map(|path| {
            let name = path
                .file_name()
                .expect("a file name")
                .to_string_lossy()
                .into_owned();
            (name, std::fs::read_to_string(&path).expect("readable"))
        })
        .collect();
    all.sort();
    all
}

#[test]
fn every_job_handed_a_personal_token_records_its_github_calls_first() {
    let workflows = workflows();
    assert!(
        workflows.iter().any(|(_, text)| text.contains(ACTION)),
        "some job runs the usage action"
    );
    let found: Vec<String> = workflows
        .iter()
        .flat_map(|(file, text)| findings(file, text))
        .collect();
    assert!(found.is_empty(), "{}", found.join("\n"));
    for (file, job, caller) in NO_RECORDED_CALLER {
        assert!(!caller.is_empty(), "{file} job `{job}` names its caller");
        assert!(
            workflows
                .iter()
                .any(|(name, text)| name == file && text.contains(&format!("\n  {job}:"))),
            "NO_RECORDED_CALLER names {file} job `{job}`, which no workflow holds"
        );
    }
}

#[test]
fn the_rule_catches_what_it_is_for() {
    let recorded = "jobs:\n  release:\n    steps:\n      - uses: nickderobertis/onevcs/actions/github-usage@v0.76.1\n      - env:\n          GH_TOKEN: ${{ secrets.RELEASE_PLZ_TOKEN }}\n        run: gh pr list\n";
    assert!(findings("a.yml", recorded).is_empty());

    let unrecorded = "jobs:\n  release:\n    steps:\n      - uses: actions/checkout@v4\n      - env:\n          GH_TOKEN: ${{ secrets.RELEASE_PLZ_TOKEN }}\n        run: gh pr list\n";
    let found = findings("a.yml", unrecorded);
    assert!(
        found.len() == 1 && found[0].contains("job `release`"),
        "{found:?}"
    );

    let later = "jobs:\n  release:\n    steps:\n      - uses: actions/checkout@v4\n      - uses: nickderobertis/onevcs/actions/github-usage@v0.76.1\n      - env:\n          GH_TOKEN: ${{ secrets.GH_E2E_TOKEN }}\n        run: gh pr list\n";
    assert_eq!(findings("a.yml", later).len(), 1, "it has to be first");

    let inherited = "env:\n  GH_TOKEN: ${{ secrets.GH_TOKEN }}\njobs:\n  release:\n    steps:\n      - run: gh pr list\n";
    assert_eq!(
        findings("a.yml", inherited).len(),
        1,
        "a workflow's env is the job's"
    );

    let needless = "jobs:\n  build:\n    steps:\n      - uses: nickderobertis/onevcs/actions/github-usage@v0.76.1\n      - env:\n          GH_TOKEN: ${{ secrets.GITHUB_TOKEN }}\n          NODE_AUTH_TOKEN: ${{ secrets.NPM_TOKEN }}\n        run: npm publish\n";
    let found = findings("a.yml", needless);
    assert!(
        found.len() == 1 && found[0].contains("no personal token"),
        "{found:?}"
    );

    let untouched = "jobs:\n  build:\n    steps:\n      - env:\n          CARGO_REGISTRY_TOKEN: ${{ secrets.CARGO_REGISTRY_TOKEN }}\n        run: cargo publish\n";
    assert!(findings("a.yml", untouched).is_empty());
}
