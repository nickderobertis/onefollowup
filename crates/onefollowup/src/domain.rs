//! The draft's outbound domain boundaries.
use std::ffi::OsStr;
use std::io::{Read as _, Write as _};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::Error;
use crate::formats::draft::DraftRecord;

pub(crate) fn check(
    domain: &OsStr,
    title: &str,
    text: &str,
    record: &DraftRecord,
) -> Result<(), Error> {
    let errored = || Error::Failed("domain export check errored".to_owned());
    let mut fields = json!({"repository": record.repository, "run": record.batch});
    if !record.paths.is_empty() {
        fields["paths"] = json!(record.paths);
    }
    for (key, value) in [
        ("branch", &record.dispatch.branch),
        ("head", &record.dispatch.head),
        ("node", &record.author.node),
        ("member", &record.author.member),
        ("run_id", &record.run_id),
    ] {
        if let Some(value) = value {
            fields[key] = json!(value);
        }
    }
    // oneharness's export input document; `--live-history` adds the live area's history ids.
    let input = json!({"content": {"title": title, "text": text, "fields": fields}});
    let mut argv = [
        "oneharness",
        "domain",
        "export",
        "--domain",
        domain.to_str().ok_or_else(errored)?,
        "--kind",
        "follow-up",
        "--live-history",
        "--input",
        "-",
        "--json",
    ]
    .map(str::to_owned)
    .to_vec();
    // onepipeline's `CONFIG_ENV`: the sealed member's oneharness configuration, which then
    // declares the domain instead of whatever discovery finds from this working directory.
    if let Some(config) = std::env::var_os("ONEPIPELINE_SEALED_CONFIG").filter(|c| !c.is_empty()) {
        argv.push("--config".to_owned());
        // Untested: unreachable through the CLI, whose settings resolution reads the whole
        // environment as UTF-8 first; kept so the library errors rather than panics.
        argv.push(config.into_string().map_err(|_| errored())?);
    }
    let environment = std::env::vars_os()
        .map(|(key, value)| {
            Ok((
                key.into_string().map_err(|_| errored())?,
                value.into_string().map_err(|_| errored())?,
            ))
        })
        .collect::<Result<Vec<_>, Error>>()?;
    let output = crate::verify::command::run(
        &argv,
        &input.to_string(),
        &std::env::current_dir().map_err(|_| errored())?,
        &environment,
    )
    .map_err(|_| errored())?;
    let response: Value = serde_json::from_str(&output.stdout).map_err(|_| errored())?;
    match (output.exit, response["verdict"].as_str()) {
        (0, Some("pass")) => Ok(()),
        (1, Some("fail")) => Err(Error::Failed("domain export verdict: fail".to_owned())),
        _ => Err(errored()),
    }
}

#[derive(Deserialize)]
struct Reply {
    exit: u8,
    stdout: String,
    stderr: String,
}

/// Intercept before clap/settings: the sandbox has neither a batch nor a store.
pub(crate) fn relay() -> Option<u8> {
    std::env::var_os("ONEHARNESS_DOMAIN")?;
    let spool = std::path::PathBuf::from(std::env::var_os("ONEPIPELINE_RELAY_SPOOL")?);
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) != Some("draft") {
        return None;
    }
    Some(match relay_request(&spool, &args[1..]) {
        Ok(reply) => {
            // The host's stdout can name a shared-store path; it never crosses inward.
            drop(reply.stdout);
            eprint!("{}", reply.stderr);
            reply.exit
        }
        Err(()) => {
            eprintln!("onefollowup: domain relay request refused or errored");
            2
        }
    })
}

fn relay_request(spool: &std::path::Path, args: &[String]) -> Result<Reply, ()> {
    let mut index = 0;
    while index < args.len() {
        let (flag, inline) = args[index]
            .split_once('=')
            .map_or((args[index].as_str(), None), |(k, v)| (k, Some(v)));
        if !["--title", "--repository", "--path", "--stamp"].contains(&flag) {
            return Err(());
        }
        let value = if let Some(value) = inline {
            value
        } else {
            index += 1;
            args.get(index).ok_or(())?
        };
        if flag == "--stamp" {
            let (key, _) = value.split_once('=').ok_or(())?;
            if !["branch", "head", "cwd"].contains(&key) {
                return Err(());
            }
        }
        index += 1;
    }
    let mut body = String::new();
    std::io::stdin().read_to_string(&mut body).map_err(|_| ())?;
    let id = format!(
        "{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().ok_or(())?
    );
    let incoming = spool.join("in");
    let temporary = incoming.join(format!(".{id}.tmp"));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(|_| ())?;
    let request = json!({"verb": "follow-up-draft", "args": args, "stdin": body});
    let written = file
        .write_all(request.to_string().as_bytes())
        .and_then(|()| file.sync_all());
    drop(file);
    if written.is_err() || std::fs::rename(&temporary, incoming.join(format!("{id}.json"))).is_err()
    {
        let _removed = std::fs::remove_file(temporary);
        return Err(());
    }
    let response = spool.join("out").join(format!("{id}.json"));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(300);
    loop {
        match std::fs::read(&response) {
            Ok(bytes) => return serde_json::from_slice(&bytes).map_err(|_| ()),
            Err(error)
                if error.kind() == std::io::ErrorKind::NotFound
                    && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Err(_) => return Err(()),
        }
    }
}
