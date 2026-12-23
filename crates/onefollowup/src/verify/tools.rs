//! The verifying agent's tools, `ticket
//! validate|search|board-status|copy|comment|re-estimate|relate`. None writes to a
//! destination: `copy`, `comment`, `re-estimate` and `relate` stage into the batch's outbox,
//! and `search` reads it — as `validate`, `copy` and `comment` do for a field value no search
//! of the batch asked about yet.

use std::io::Read as _;

use crate::api::{
    BoardComment, BoardStatus, Governed, ItemStatus, SCHEMA_VERSION, SearchHit, SearchResults,
    Staged, TicketBoardStatusArgs, TicketCommentArgs, TicketCopyArgs, TicketReEstimateArgs,
    TicketRelateArgs, TicketSearchArgs, TicketValidateArgs, TicketValidated,
};
use crate::config::{Cardinality, Check, DecidedBy, Duplicates, Settings};
use crate::error::Error;
use crate::formats::HeldPriority;
use crate::formats::batch::{BatchState, Merged, Read};
use crate::formats::markers::CommentMarker;
use crate::formats::outbox::{Outbox, StagedWrite};
use crate::store::{Search, SearchIn};
use crate::verify::context::Batch;
use crate::verify::decide::{self, read_of};
use crate::verify::relations::{self, Graph, Scope};
use crate::verify::render::{self, Common};
use crate::verify::ticket::{self, Context, SLUG, TicketFile};
use crate::verify::{command, journal};

/// Every rule `ticket` breaks, held to the batch's input set when it was prepared.
///
/// # Errors
///
/// The batch's journal, which says whether the ticket was already copied, cannot be read.
pub fn ticket_problems(
    batch: &Batch<'_>,
    state: Option<&BatchState>,
    ticket: &TicketFile,
) -> Result<Vec<String>, Error> {
    let filed = match state.and_then(|state| state.tickets.get(&ticket.slug)) {
        Some(item) => journal::bound(&journal::read(batch)?).contains_key(item),
        None => false,
    };
    Ok(problems_of(batch, state, ticket, filed))
}

/// Every rule a ticket the comment pass changed breaks: one already copied to its item.
#[must_use]
pub fn filed_ticket_problems(batch: &Batch<'_>, ticket: &TicketFile) -> Vec<String> {
    problems_of(batch, None, ticket, true)
}

fn problems_of(
    batch: &Batch<'_>,
    state: Option<&BatchState>,
    ticket: &TicketFile,
    filed: bool,
) -> Vec<String> {
    let inputs: Option<Vec<String>> =
        state.map(|state| state.inputs.iter().map(|input| input.id.clone()).collect());
    let transcripts: Vec<String> = state
        .map(|state| {
            state
                .inputs
                .iter()
                .filter_map(|input| input.transcript.clone())
                .collect()
        })
        .unwrap_or_default();
    let kind = ticket.kind(batch.config);
    let template = batch.ticket_template(kind);
    let destination = kind.map_or_else(
        || batch.config.destination.clone(),
        |kind| batch.destination_of(kind),
    );
    let common = kind.map(|kind| Common {
        config: batch.config,
        kind,
        batch: &batch.batch,
        destination: &destination,
    });
    let mut problems = ticket::problems(
        ticket,
        batch.config,
        &Context {
            batch: &batch.batch,
            inputs: inputs.as_deref(),
            transcripts: &transcripts,
            template: &template,
            namespace: &batch.config.namespace,
            common,
            filed,
        },
    );
    if let Err(missing) = ticket::assets(ticket::directory(&ticket.path), &ticket.body) {
        problems.extend(missing);
    }
    if let Some(kind) = kind {
        for check in kind.checks() {
            if let Check::Command(argv) = check {
                problems.extend(command_check(
                    batch,
                    state,
                    ticket,
                    kind,
                    &destination,
                    &argv,
                ));
            }
        }
    }
    problems
}

/// What a `{command: [...]}` check prints of `ticket`, given it as one JSON document on stdin:
/// its authored body, its rendered body (`null` when it does not render), its record and its
/// kind. Exit 0 and no output accepts it; otherwise each line it printed is a refusal.
fn command_check(
    batch: &Batch<'_>,
    state: Option<&BatchState>,
    ticket: &TicketFile,
    kind: &crate::config::Kind,
    destination: &str,
    argv: &[String],
) -> Vec<String> {
    let rendered = trial_render(batch, state, ticket, kind, destination).ok();
    let document = serde_json::json!({
        "schema_version": 1,
        "authored_body": ticket.body,
        "rendered_body": rendered,
        "record": ticket.record_value,
        "kind": kind.name,
    });
    let name = argv.join(" ");
    let ran = match command::run(
        argv,
        &document.to_string(),
        batch.settings.working_directory(),
        batch.settings.environment(),
    ) {
        Ok(ran) => ran,
        Err(message) => return vec![format!("the check command `{name}` did not run: {message}")],
    };
    let printed: Vec<String> = ran
        .stdout
        .lines()
        .chain(ran.stderr.lines())
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect();
    if ran.exit == 0 && printed.is_empty() {
        return Vec::new();
    }
    if printed.is_empty() {
        return vec![format!(
            "the check command `{name}` exited {} and printed nothing",
            ran.exit
        )];
    }
    printed
}

/// `ticket validate`.
///
/// # Errors
///
/// A refused batch id, or no such ticket.
pub fn validate(settings: &Settings, args: TicketValidateArgs) -> Result<TicketValidated, Error> {
    let batch = Batch::new(settings, &args.batch)?;
    let state = batch.read_state()?;
    let ticket = batch.ticket(&args.ticket)?;
    let problems = ticket_problems(&batch, state.as_ref(), &ticket)?;
    let (absent_targets, asked) = match state {
        Some(mut state) if !batch.config.relations.is_empty() => {
            let asked = ask_targets(&batch, &mut state, &ticket)?;
            batch.save_state(&state)?;
            let journal = journal::read(&batch)?;
            let graph = Graph::of(
                &batch,
                &state,
                &batch.outbox()?,
                &journal::bound(&journal),
                Scope::Written,
            )?;
            let absent = graph
                .absent
                .into_iter()
                .filter(|absent| absent.ticket == ticket.slug)
                .collect();
            (absent, asked)
        }
        _ => (Vec::new(), Asked::default()),
    };
    Ok(TicketValidated {
        schema_version: SCHEMA_VERSION,
        batch: batch.batch,
        ticket: ticket.slug,
        sound: problems.is_empty(),
        problems,
        absent_targets,
        store_operations: asked.operations,
        governed: asked.governed,
    })
}

fn hit(read: &crate::store::StoreItem) -> SearchHit {
    SearchHit {
        item: read.id.clone(),
        title: read.title.clone(),
        status: Some(ItemStatus {
            category: read.status.category.clone(),
            name: read.status.name.clone(),
        }),
        url: read.url.clone(),
    }
}

/// `ticket search`: one `task find` of every question asked.
///
/// # Errors
///
/// A batch not prepared, an unnarrowed question, or the store's refusal.
pub fn search(settings: &Settings, args: TicketSearchArgs) -> Result<SearchResults, Error> {
    let batch = Batch::new(settings, &args.batch)?;
    let mut state = batch.state()?;
    let questions: Vec<String> = std::iter::once(&args.query)
        .chain(&args.queries)
        .map(|query| query.trim().to_owned())
        .collect();
    if let Some(empty) = questions.iter().position(String::is_empty) {
        return Err(Error::Refused(format!(
            "question {} is narrowed by nothing; ask the destination for words an item would carry",
            empty + 1
        )));
    }
    let destination = batch
        .ticket(&args.ticket)
        .ok()
        .and_then(|ticket| {
            ticket
                .kind(batch.config)
                .map(|kind| batch.destination_of(kind))
        })
        .unwrap_or_else(|| batch.config.destination.clone());
    let store = batch.store()?;
    let searches: Vec<Search> = questions
        .iter()
        .enumerate()
        .map(|(at, question)| Search {
            key: format!("search:{}:{at}", args.ticket),
            text: Some(question.clone()),
            within: SearchIn::Both,
            ..Search::default()
        })
        .collect();
    let found = store.find(&destination, &searches)?;
    let mut hits: Vec<SearchHit> = Vec::new();
    for answer in &found {
        for item in &answer.items {
            if !hits.iter().any(|one| one.item == item.id) {
                hits.push(hit(item));
            }
            match state.reads.iter_mut().find(|read| read.item.id == item.id) {
                Some(read) => {
                    if !read.found_by.contains(&answer.key) {
                        read.found_by.push(answer.key.clone());
                    }
                }
                None => state.reads.push(Read {
                    item: item.clone(),
                    comments: None,
                    found_by: vec![answer.key.clone()],
                }),
            }
        }
    }
    batch.save_state(&state)?;
    Ok(SearchResults {
        schema_version: SCHEMA_VERSION,
        batch: batch.batch,
        ticket: args.ticket,
        query: args.query,
        hits,
        store_operations: store.operations(),
        governed: Governed::of(&store),
    })
}

fn held_priority(word: &str) -> HeldPriority {
    serde_json::from_value(serde_json::Value::from(word)).unwrap_or(HeldPriority::None)
}

/// `ticket board-status`: an item as prepare read it, or the status and priority a ticket
/// would be copied with.
///
/// # Errors
///
/// A batch not prepared, or an item it did not read, or a ticket it cannot decide.
pub fn board_status(
    settings: &Settings,
    args: TicketBoardStatusArgs,
) -> Result<BoardStatus, Error> {
    let batch = Batch::new(settings, &args.batch)?;
    let state = batch.state()?;
    if batch.is_destination_item(&args.item) {
        let read = read_of(&state, &args.item).ok_or_else(|| {
            Error::Refused(format!(
                "prepare did not read `{}`; search for it, or prepare the batch again",
                args.item
            ))
        })?;
        return Ok(item_status(&batch, read));
    }
    let ticket = batch.ticket(&args.item)?;
    let journal = journal::read(&batch)?;
    let bound = journal::bound(&journal);
    let outbox = batch.outbox()?;
    let graph = Graph::of(&batch, &state, &outbox, &bound, Scope::Staged)?;
    let decision = decide::decide(
        &batch,
        &state,
        &bound,
        &journal::latest(&journal, state.read_at_receipt),
        &graph,
        &outbox,
        &ticket,
    )
    .map_err(Error::Refused)?;
    let (title, version, url, comments) = match &decision.read {
        Some(read) => {
            let status = item_status(&batch, read);
            (status.title, status.version, status.url, status.comments)
        }
        None => (ticket.title.clone(), None, None, Vec::new()),
    };
    Ok(BoardStatus {
        schema_version: SCHEMA_VERSION,
        batch: batch.batch.clone(),
        item: decision
            .card
            .clone()
            .unwrap_or_else(|| batch.ticket_key(&ticket.slug)),
        title,
        status: Some(ItemStatus {
            category: batch.category_of(decision.status_role),
            name: decision.status_role.as_str().to_owned(),
        }),
        priority: held_priority(ticket::priority_word(decision.priority)),
        version,
        url,
        comments,
        status_role: Some(decision.status_role),
        priority_estimate: Some(decision.estimate.level),
        estimate_line: decision.estimate.line.clone(),
    })
}

fn item_status(batch: &Batch<'_>, read: &Read) -> BoardStatus {
    let item = &read.item;
    BoardStatus {
        schema_version: SCHEMA_VERSION,
        batch: batch.batch.clone(),
        item: item.id.clone(),
        title: item.title.clone(),
        status: Some(ItemStatus {
            category: item.status.category.clone(),
            name: item.status.name.clone(),
        }),
        priority: held_priority(&item.priority),
        version: item.version.clone(),
        url: item.url.clone(),
        comments: read
            .comments
            .iter()
            .flatten()
            .map(|comment| BoardComment {
                id: comment.id.clone(),
                author: comment.author.clone(),
                url: comment.url.clone(),
                last_changed: comment.last_changed.clone().unwrap_or_default(),
                body: comment.body.clone(),
            })
            .collect(),
        status_role: batch.role_of(&item.status.category),
        priority_estimate: decide::item_record(batch, read).map(|record| record.priority_estimate),
        estimate_line: None,
    }
}

/// Stage `write`, replacing the staged write `same` names, and answer where it sits.
fn stage(outbox: &mut Outbox, write: StagedWrite, same: impl Fn(&StagedWrite) -> bool) -> usize {
    match outbox.writes.iter().position(same) {
        Some(at) => {
            outbox.writes[at] = write;
            at
        }
        None => {
            outbox.writes.push(write);
            outbox.writes.len() - 1
        }
    }
}

fn casefolded(value: &str) -> String {
    relations::folded(value)
}

fn is_open(category: &str) -> bool {
    !matches!(category, "done" | "cancelled")
}

/// `ticket copy`: stage a ticket's copy, refusing one `ticket validate` refuses, and
/// treating a new ticket of a `same` kind whose listed values an open item or a staged
/// ticket of its kind already carries as that ticket.
///
/// # Errors
///
/// A batch not prepared, no such ticket, or a ticket the rules refuse — receipted, with
/// nothing staged.
pub fn copy(settings: &Settings, args: TicketCopyArgs) -> Result<Staged, Error> {
    let batch = Batch::new(settings, &args.batch)?;
    let mut state = batch.state()?;
    let ticket = batch.ticket(&args.ticket)?;
    let key = batch.ticket_key(&ticket.slug);
    let problems = ticket_problems(&batch, Some(&state), &ticket)?;
    if !problems.is_empty() {
        let message = problems.join("; ");
        journal::append(
            &batch,
            &[journal::refused_copy(
                &batch.batch,
                &key,
                None,
                "invalid",
                &message,
            )],
        )?;
        return Err(Error::Refused(format!(
            "the ticket `{}` is not sound, so nothing was staged: {message}",
            ticket.slug
        )));
    }
    let kind = ticket
        .kind(batch.config)
        .ok_or_else(|| Error::Refused("the ticket's kind is not configured".to_owned()))?;
    let destination = batch.destination_of(kind);
    let mut outbox = batch.outbox()?;
    let journal = journal::read(&batch)?;
    let bound = journal::bound(&journal);
    let is_new = state
        .tickets
        .get(&ticket.slug)
        .is_none_or(|item| !bound.contains_key(item));
    if let Duplicates::Same(fields) = &kind.duplicates
        && is_new
        && !ticket.withdrawn()
    {
        let values: Vec<String> = fields
            .iter()
            .map(|field| casefolded(ticket.field(field).unwrap_or_default()))
            .collect();
        if values.iter().all(|value| !value.is_empty()) {
            let asked: Vec<(String, String)> = fields
                .iter()
                .map(|field| {
                    (
                        field.clone(),
                        ticket.field(field).unwrap_or_default().trim().to_owned(),
                    )
                })
                .collect();
            let Asked {
                operations: store_operations,
                governed,
            } = ask_values(&batch, &mut state, &asked, &destination)?;
            let carries = |field_value: &dyn Fn(&str) -> Option<String>| {
                fields.iter().zip(&values).all(|(field, value)| {
                    field_value(field).is_some_and(|held| casefolded(&held) == *value)
                })
            };
            let matched = state.reads.iter().find(|read| {
                read.item.id.starts_with(&format!("{destination}:"))
                    && is_open(&read.item.status.category)
                    && decide::item_record(&batch, read).is_some_and(|record| {
                        record.kind.as_deref().unwrap_or(&batch.config.default_kind) == kind.name
                            && carries(&|field| {
                                record
                                    .fields
                                    .as_ref()
                                    .and_then(|held| held.get(field).cloned())
                            })
                    })
            });
            if let Some(read) = matched.cloned() {
                let root_cause = decide::item_record(&batch, &read)
                    .map_or_else(|| ticket.slug.clone(), |record| record.root_cause);
                let evidence = ticket
                    .section(&kind.evidence_section)
                    .filter(|evidence| !evidence.is_empty())
                    .ok_or_else(|| {
                        Error::Refused(format!(
                            "the ticket `{}` is `{}` already filed, and carries no `## {}` to stage there",
                            ticket.slug, read.item.id, kind.evidence_section
                        ))
                    })?;
                let record = ticket.record.as_ref().ok_or_else(|| {
                    Error::Refused("the ticket's record does not read".to_owned())
                })?;
                let sources = record_sources(&state, record);
                let body = evidence_comment(
                    &batch,
                    &read,
                    &root_cause,
                    &serde_json::json!({
                        "evidence": evidence,
                        "bears_on": null,
                        "question": null,
                        "sources": sources,
                    }),
                )?;
                let item = read.item.id.clone();
                let write = StagedWrite::Comment {
                    item: item.clone(),
                    root_cause: root_cause.clone(),
                    body,
                };
                let index = stage(
                    &mut outbox,
                    write.clone(),
                    |one| matches!(one, StagedWrite::Comment { item: i, root_cause: r, .. } if *i == item && *r == root_cause),
                );
                outbox
                    .writes
                    .retain(|one| !matches!(one, StagedWrite::Copy { ticket: t, .. } if *t == key));
                let index = outbox
                    .writes
                    .iter()
                    .position(|one| *one == write)
                    .unwrap_or(index);
                state.merged.retain(|merged| merged.ticket != ticket.slug);
                state.merged.push(Merged {
                    ticket: ticket.slug.clone(),
                    into: item.clone(),
                });
                batch.save_outbox(&outbox)?;
                batch.save_state(&state)?;
                return Ok(Staged {
                    schema_version: SCHEMA_VERSION,
                    batch: batch.batch,
                    index,
                    write,
                    matched: Some(item),
                    store_operations,
                    governed,
                });
            }
            for other in batch.tickets()? {
                if other.slug == ticket.slug || other.kind_name(batch.config) != kind.name {
                    continue;
                }
                let other_key = batch.ticket_key(&other.slug);
                let staged = outbox.writes.iter().position(
                    |one| matches!(one, StagedWrite::Copy { ticket: t, .. } if *t == other_key),
                );
                if let Some(index) = staged
                    && carries(&|field| other.field(field).map(str::to_owned))
                {
                    state.merged.retain(|merged| merged.ticket != ticket.slug);
                    state.merged.push(Merged {
                        ticket: ticket.slug.clone(),
                        into: other.slug.clone(),
                    });
                    batch.save_state(&state)?;
                    return Ok(Staged {
                        schema_version: SCHEMA_VERSION,
                        batch: batch.batch,
                        index,
                        write: outbox.writes[index].clone(),
                        matched: Some(other_key),
                        store_operations,
                        governed,
                    });
                }
            }
        }
    }
    // The destination body and projections are rendered now, as `publish` renders them, so a
    // template that cannot render this ticket refuses it here with nothing staged.
    if let Err(message) = trial_render(&batch, Some(&state), &ticket, kind, &destination) {
        journal::append(
            &batch,
            &[journal::refused_copy(
                &batch.batch,
                &key,
                None,
                "invalid",
                &message,
            )],
        )?;
        return Err(Error::Refused(format!(
            "the ticket `{}` does not render, so nothing was staged: {message}",
            ticket.slug
        )));
    }
    let write = StagedWrite::Copy {
        ticket: key.clone(),
        destination,
    };
    let index = stage(
        &mut outbox,
        write.clone(),
        |one| matches!(one, StagedWrite::Copy { ticket: t, .. } if *t == key),
    );
    state.merged.retain(|merged| merged.ticket != ticket.slug);
    batch.save_outbox(&outbox)?;
    batch.save_state(&state)?;
    Ok(Staged {
        schema_version: SCHEMA_VERSION,
        batch: batch.batch,
        index,
        write,
        matched: None,
        store_operations: Vec::new(),
        governed: Governed::default(),
    })
}

/// The key a search of `destination` for a field's value is remembered by.
#[must_use]
pub fn asked(destination: &str, field: &str, value: &str) -> String {
    format!("{destination}:{field}={value}")
}

/// Ask `destination` about the field values prepare's search did not cover, in one search,
/// adding what it finds to the batch's reads.
fn ask_values(
    batch: &Batch<'_>,
    state: &mut BatchState,
    values: &[(String, String)],
    destination: &str,
) -> Result<Asked, Error> {
    let mut searches = Vec::new();
    for (field, value) in values {
        let value = value.clone();
        let key = asked(destination, field, &value);
        if state.searched_values.contains(&key) {
            continue;
        }
        let at = state.searched_values.len();
        searches.push(Search {
            key: format!("value:{at}"),
            metadata: vec![(
                format!("{}/fields/{field}", batch.record_key()),
                value.clone(),
            )],
            ..Search::default()
        });
        searches.push(Search {
            key: format!("value-text:{at}"),
            text: Some(value),
            within: SearchIn::Content,
            ..Search::default()
        });
        state.searched_values.push(key);
    }
    if searches.is_empty() {
        return Ok(Asked::default());
    }
    let store = batch.store()?;
    let reads_before = state.reads.len();
    for found in store.find(destination, &searches)? {
        for item in found.items {
            if !state.reads.iter().any(|read| read.item.id == item.id) {
                state.reads.push(Read {
                    item,
                    comments: None,
                    found_by: vec![found.key.clone()],
                });
            }
        }
    }
    // An item found here is read with its comments, as prepare reads one, so its occurrences
    // count wherever it is related.
    let added: Vec<String> = state.reads[reads_before..]
        .iter()
        .map(|read| read.item.id.clone())
        .collect();
    if !added.is_empty() && !batch.config.relations.is_empty() {
        for (read, detail) in state.reads[reads_before..]
            .iter_mut()
            .zip(store.read(&added, true)?)
        {
            if let Some(item) = detail.item {
                read.item = item;
            }
            read.comments = detail.comments;
        }
    }
    Ok(Asked {
        operations: store.operations(),
        governed: Governed::of(&store),
    })
}

/// Ask each relation's `to` destination about a ticket's values of the fields its match
/// compares, so an absent target is told from one not yet searched for.
fn ask_targets(
    batch: &Batch<'_>,
    state: &mut BatchState,
    ticket: &TicketFile,
) -> Result<Asked, Error> {
    let mut operations = Asked::default();
    for relation in &batch.config.relations {
        let DecidedBy::Match(fields) = &relation.decided_by else {
            continue;
        };
        if ticket.kind_name(batch.config) != relation.from {
            continue;
        }
        let Some(kind) = batch.kind(&relation.to) else {
            continue;
        };
        let values: Vec<(String, String)> = fields
            .iter()
            .map(|field| {
                (
                    field.clone(),
                    ticket.field(field).unwrap_or_default().trim().to_owned(),
                )
            })
            .filter(|(_, value)| !value.is_empty())
            .collect();
        operations.extend(ask_values(
            batch,
            state,
            &values,
            &batch.destination_of(kind),
        )?);
    }
    Ok(operations)
}

/// `ticket comment`: stage this batch's evidence comment on another batch's item — given
/// the declared fields observed, on the most specific existing ticket they name.
///
/// # Errors
///
/// A batch not prepared, an item it did not read or that is this batch's own, a root cause
/// that is not a slug, empty evidence, or an item less specific than the existing ticket the
/// observed fields name.
pub fn comment(settings: &Settings, args: TicketCommentArgs) -> Result<Staged, Error> {
    let batch = Batch::new(settings, &args.batch)?;
    let mut state = batch.state()?;
    let mut store_operations = Vec::new();
    let mut governed = Governed::default();
    let item = if args.fields.is_empty() {
        args.item.clone().ok_or_else(|| {
            Error::Refused(
                "name the item with `--item`, or the declared fields observed with `--field`"
                    .to_owned(),
            )
        })?
    } else {
        let (item, asked) = most_specific(&batch, &mut state, &args)?;
        batch.save_state(&state)?;
        store_operations = asked.operations;
        governed = asked.governed;
        item
    };
    let read = read_of(&state, &item).ok_or_else(|| {
        Error::Refused(format!(
            "`{item}` is not an item this batch read: search for it, or prepare the batch again"
        ))
    })?;
    let root_cause = match &args.root_cause {
        Some(root_cause) => root_cause.clone(),
        None => decide::item_record(&batch, read)
            .map(|record| record.root_cause)
            .ok_or_else(|| {
                Error::Refused(format!(
                    "`{item}` carries no record naming its root cause: name it with `--root-cause`"
                ))
            })?,
    };
    if !SLUG.is_match(&root_cause) {
        return Err(Error::Refused(format!(
            "`{root_cause}` is not a root-cause slug"
        )));
    }
    if decide::item_record(&batch, read)
        .is_some_and(|record| record.created_by_batch == batch.batch)
    {
        return Err(Error::Refused(format!(
            "`{item}` is this batch's own item: stage its ticket again with `ticket copy` instead"
        )));
    }
    let evidence = match args.evidence {
        Some(evidence) => evidence,
        None => {
            let mut evidence = String::new();
            std::io::stdin()
                .read_to_string(&mut evidence)
                .map_err(|error| Error::Failed(format!("stdin could not be read: {error}")))?;
            evidence
        }
    };
    if evidence.trim().is_empty() {
        return Err(Error::Refused(
            "the evidence, read from stdin, is empty".to_owned(),
        ));
    }
    let bears_on = part_file(args.bears_on_file.as_deref(), "--bears-on-file")?;
    let question = part_file(args.question_file.as_deref(), "--question-file")?;
    let namespace = &batch.config.namespace;
    let mut problems = render::reserved_lines(&evidence, namespace, "the evidence");
    for (what, part) in [
        ("the bears-on paragraph", &bears_on),
        ("the question", &question),
    ] {
        if let Some(part) = part {
            problems.extend(render::reserved_lines(part, namespace, what));
        }
    }
    let sources = match &args.sources_file {
        Some(path) => Some(comment_sources(&batch, &state, path, &mut problems)?),
        None => None,
    };
    if !problems.is_empty() {
        return Err(Error::Refused(format!(
            "nothing was staged: {}",
            problems.join("; ")
        )));
    }
    let body = evidence_comment(
        &batch,
        read,
        &root_cause,
        &serde_json::json!({
            "evidence": evidence,
            "bears_on": bears_on,
            "question": question,
            "sources": sources,
        }),
    )?;
    let write = StagedWrite::Comment {
        item: item.clone(),
        root_cause: root_cause.clone(),
        body,
    };
    let mut outbox = batch.outbox()?;
    let index = stage(
        &mut outbox,
        write.clone(),
        |one| matches!(one, StagedWrite::Comment { item: i, root_cause: r, .. } if *i == item && *r == root_cause),
    );
    batch.save_outbox(&outbox)?;
    Ok(Staged {
        schema_version: SCHEMA_VERSION,
        batch: batch.batch,
        index,
        write,
        matched: (!args.fields.is_empty()).then_some(item),
        store_operations,
        governed,
    })
}

/// The most specific existing ticket the observed fields name: of the `same` kinds whose
/// listed fields they fill, the open item read whose values equal theirs, a kind being more
/// specific than the `to` of a match-decided relation from it. Given `--item`, that item, unless
/// it is less specific than the one the fields name.
fn most_specific(
    batch: &Batch<'_>,
    state: &mut BatchState,
    args: &TicketCommentArgs,
) -> Result<(String, Asked), Error> {
    let config = batch.config;
    let mut observed: Vec<(String, String)> = Vec::new();
    for pair in &args.fields {
        let (name, value) = pair.split_once('=').unwrap_or((pair.as_str(), ""));
        if !config.fields.contains_key(name) {
            return Err(Error::Refused(format!(
                "`{name}` is not a declared field; the fields are {}",
                config
                    .fields
                    .keys()
                    .map(|one| format!("`{one}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )));
        }
        if !value.trim().is_empty() {
            observed.push((name.to_owned(), value.trim().to_owned()));
        }
    }
    let value_of = |field: &str| {
        observed
            .iter()
            .find(|(name, _)| name == field)
            .map(|(_, value)| value.clone())
    };
    let kinds: Vec<(&crate::config::Kind, &[String])> = config
        .kinds
        .iter()
        .filter_map(|kind| kind.duplicates.same().map(|fields| (kind, fields)))
        .filter(|(_, fields)| fields.iter().all(|field| value_of(field).is_some()))
        .collect();
    let mut operations = Asked::default();
    let mut found: Vec<(String, String)> = Vec::new();
    for (kind, fields) in &kinds {
        let destination = batch.destination_of(kind);
        let values: Vec<(String, String)> = fields
            .iter()
            .map(|field| (field.clone(), value_of(field).unwrap_or_default()))
            .collect();
        operations.extend(ask_values(batch, state, &values, &destination)?);
        let item = state.reads.iter().find(|read| {
            read.item.id.starts_with(&format!("{destination}:"))
                && is_open(&read.item.status.category)
                && decide::item_record(batch, read).is_some_and(|record| {
                    record.kind.as_deref().unwrap_or(&config.default_kind) == kind.name
                        && values.iter().all(|(field, value)| {
                            record
                                .fields
                                .as_ref()
                                .and_then(|held| held.get(field))
                                .is_some_and(|held| casefolded(held) == casefolded(value))
                        })
                })
        });
        if let Some(read) = item {
            found.push((kind.name.clone(), read.item.id.clone()));
        }
    }
    let specific = found
        .iter()
        .find(|(kind, _)| {
            !found
                .iter()
                .any(|(other, _)| other != kind && more_specific(config, other, kind))
        })
        .cloned();
    match (&args.item, specific) {
        (None, Some((_, item))) => Ok((item, operations)),
        (None, None) => Err(Error::Refused(format!(
            "no existing ticket of a `same` kind carries {}: write and stage a ticket of the kind the evidence is",
            observed
                .iter()
                .map(|(name, value)| format!("`{name}` `{value}`"))
                .collect::<Vec<_>>()
                .join(" and ")
        ))),
        (Some(named), Some((kind, item))) if *named != item => {
            let named_kind = found
                .iter()
                .find(|(_, one)| one == named)
                .map(|(kind, _)| kind.clone())
                .or_else(|| {
                    read_of(state, named)
                        .and_then(|read| decide::item_record(batch, read))
                        .map(|record| record.kind.unwrap_or_else(|| config.default_kind.clone()))
                });
            if named_kind.is_some_and(|named_kind| more_specific(config, &kind, &named_kind)) {
                return Err(Error::Refused(format!(
                    "`{item}`, a `{kind}`, is the most specific existing ticket the observed fields name, and `{named}` is less specific: comment on `{item}`; nothing was staged"
                )));
            }
            Ok((named.clone(), operations))
        }
        (Some(named), _) => Ok((named.clone(), operations)),
    }
}

/// Whether `kind` is more specific than `than`: the `from` of a match-decided relation to it,
/// directly or through others.
fn more_specific(config: &crate::config::Config, kind: &str, than: &str) -> bool {
    let mut reached = vec![kind.to_owned()];
    let mut at = 0;
    while at < reached.len() {
        let current = reached[at].clone();
        for relation in &config.relations {
            if relation.from == current
                && matches!(relation.decided_by, DecidedBy::Match(_))
                && !reached.contains(&relation.to)
            {
                if relation.to == than {
                    return true;
                }
                reached.push(relation.to.clone());
            }
        }
        at += 1;
    }
    false
}

/// `ticket relate`: stage an edge of a relation the agent decides, refusing an unknown
/// relation, one decided by matching fields, ends of the wrong kinds, and a second edge from
/// one ticket of a many-to-one relation.
///
/// # Errors
///
/// A batch not prepared, or an edge the rules refuse: nothing is staged.
pub fn relate(settings: &Settings, args: TicketRelateArgs) -> Result<Staged, Error> {
    let batch = Batch::new(settings, &args.batch)?;
    let state = batch.state()?;
    let mut outbox = batch.outbox()?;
    let bound = journal::bound(&journal::read(&batch)?);
    let graph = Graph::of(&batch, &state, &outbox, &bound, Scope::Staged)?;
    let refused = |message: String| Error::Refused(format!("{message}; nothing was staged"));
    let (from, to) = graph
        .asserted(&batch, &state, &args.relation, &args.from, &args.to)
        .map_err(refused)?;
    let relation = graph
        .relation(&batch, &args.relation)
        .ok_or_else(|| refused(format!("`{}` is not a configured relation", args.relation)))?;
    if relation.cardinality == Cardinality::ManyToOne {
        let at = relations::identity(&batch, &state, &bound, &from);
        let target = relations::identity(&batch, &state, &bound, &to);
        if let Some(other) = graph.all(&batch, &state, &bound).iter().find(|edge| {
            edge.relation == relation.name
                && relations::identity(&batch, &state, &bound, &edge.from) == at
                && relations::identity(&batch, &state, &bound, &edge.to) != target
        }) {
            return Err(refused(format!(
                "the relation `{}` is many-to-one, and {} already has its edge to {}",
                relation.name,
                relations::named(&batch, &from),
                relations::named(&batch, &other.to)
            )));
        }
    }
    let write = StagedWrite::Relate {
        relation: relation.name.clone(),
        from: relations::spelled(&batch, &from),
        to: relations::spelled(&batch, &to),
    };
    let index = stage(&mut outbox, write.clone(), |one| *one == write);
    batch.save_outbox(&outbox)?;
    Ok(Staged {
        schema_version: SCHEMA_VERSION,
        batch: batch.batch,
        index,
        write,
        matched: None,
        store_operations: Vec::new(),
        governed: Governed::default(),
    })
}

/// `ticket re-estimate`: stage the estimate an item's recounted occurrences give.
///
/// # Errors
///
/// A batch not prepared, or an item it cannot estimate.
pub fn re_estimate(settings: &Settings, args: TicketReEstimateArgs) -> Result<Staged, Error> {
    let batch = Batch::new(settings, &args.batch)?;
    let state = batch.state()?;
    let mut outbox = batch.outbox()?;
    let bound = journal::bound(&journal::read(&batch)?);
    let graph = Graph::of(&batch, &state, &outbox, &bound, Scope::Staged)?;
    let (estimated, _, _, _) =
        decide::re_estimate(&batch, &state, &outbox, &bound, &graph, &args.item)
            .map_err(Error::Refused)?;
    let write = StagedWrite::ReEstimate {
        item: args.item.clone(),
        priority_estimate: estimated.level,
    };
    let index = stage(
        &mut outbox,
        write.clone(),
        |one| matches!(one, StagedWrite::ReEstimate { item, .. } if *item == args.item),
    );
    batch.save_outbox(&outbox)?;
    Ok(Staged {
        schema_version: SCHEMA_VERSION,
        batch: batch.batch,
        index,
        write,
        matched: None,
        store_operations: Vec::new(),
        governed: Governed::default(),
    })
}

/// The text of a part `ticket comment` was handed in a file, trimmed; an empty one is none.
fn part_file(path: Option<&std::path::Path>, flag: &str) -> Result<Option<String>, Error> {
    let Some(path) = path else {
        return Ok(None);
    };
    let text = std::fs::read_to_string(path).map_err(|error| {
        Error::Refused(format!(
            "{flag} {} could not be read: {error}; nothing was staged",
            path.display()
        ))
    })?;
    Ok(Some(text.trim().to_owned()).filter(|text| !text.is_empty()))
}

/// The keys a `--sources-file` holds, exactly.
const SOURCE_KEYS: [&str; 4] = ["host", "basis", "drafts", "witnesses"];

/// The sources a `--sources-file` states, validated as a ticket record's are, with each
/// draft's source and transcript read from the batch's input set; each problem is added to
/// `problems`.
fn comment_sources(
    batch: &Batch<'_>,
    state: &BatchState,
    path: &std::path::Path,
    problems: &mut Vec<String>,
) -> Result<serde_json::Value, Error> {
    use serde_json::Value;
    let text = std::fs::read_to_string(path).map_err(|error| {
        Error::Refused(format!(
            "--sources-file {} could not be read: {error}; nothing was staged",
            path.display()
        ))
    })?;
    let shape = || {
        Error::Refused(format!(
            "--sources-file {} is not one JSON object holding exactly {}; nothing was staged",
            path.display(),
            SOURCE_KEYS.map(|key| format!("`{key}`")).join(", ")
        ))
    };
    let Ok(Value::Object(held)) = serde_json::from_str::<Value>(&text) else {
        return Err(shape());
    };
    let mut keys: Vec<&str> = held.keys().map(String::as_str).collect();
    keys.sort_unstable();
    let mut wanted = SOURCE_KEYS;
    wanted.sort_unstable();
    if keys != wanted {
        return Err(shape());
    }
    let strings = |key: &str| -> Option<Vec<String>> {
        held[key]
            .as_array()?
            .iter()
            .map(|one| one.as_str().map(str::to_owned))
            .collect()
    };
    let host = held["host"].as_str().unwrap_or_default().to_owned();
    if !ticket::is_host(&host) {
        problems.push(format!(
            "the sources' `host` {} is not a host name as `hostname` prints one",
            held["host"]
        ));
    }
    let basis: Option<indexmap::IndexMap<String, String>> =
        held["basis"].as_object().and_then(|map| {
            map.iter()
                .map(|(origin, commit)| {
                    commit
                        .as_str()
                        .map(|commit| (origin.clone(), commit.to_owned()))
                })
                .collect()
        });
    let basis = basis.unwrap_or_else(|| {
        problems.push("the sources' `basis` is not an object of origin to commit".to_owned());
        indexmap::IndexMap::new()
    });
    if held["basis"]
        .as_object()
        .is_some_and(serde_json::Map::is_empty)
    {
        problems.push("the sources' `basis` names no repository".to_owned());
    }
    problems.extend(ticket::basis_problems(&basis));
    let drafts = strings("drafts").unwrap_or_else(|| {
        problems.push("the sources' `drafts` is not a list of draft ids".to_owned());
        Vec::new()
    });
    for draft in &drafts {
        if !state.inputs.iter().any(|input| &input.id == draft) {
            problems.push(format!(
                "the sources name the draft `{draft}`, which is not one of batch `{}`'s inputs",
                batch.batch
            ));
        }
    }
    let witnesses = strings("witnesses").unwrap_or_else(|| {
        problems.push("the sources' `witnesses` is not a list of witnesses".to_owned());
        Vec::new()
    });
    problems.extend(render::witness_problems(&witnesses, &basis));
    let (draft_sources, transcripts) = draft_fields(&state.inputs, &drafts, None, None);
    Ok(serde_json::json!({
        "host": host,
        "basis": basis,
        "drafts": drafts,
        "witnesses": witnesses,
        "draft_sources": draft_sources,
        "transcripts": transcripts,
    }))
}

/// Each draft's source, and the transcript of each that names one, in `drafts`' order: what
/// `held` already records kept as recorded, every other read from the batch's input set.
#[must_use]
pub fn draft_fields(
    inputs: &[crate::formats::batch::Input],
    drafts: &[String],
    held_sources: Option<&indexmap::IndexMap<String, String>>,
    held_transcripts: Option<&indexmap::IndexMap<String, String>>,
) -> (
    indexmap::IndexMap<String, String>,
    indexmap::IndexMap<String, String>,
) {
    let mut sources = indexmap::IndexMap::new();
    let mut transcripts = indexmap::IndexMap::new();
    for draft in drafts {
        if let Some(source) = held_sources.and_then(|held| held.get(draft)) {
            sources.insert(draft.clone(), source.clone());
            if let Some(transcript) = held_transcripts.and_then(|held| held.get(draft)) {
                transcripts.insert(draft.clone(), transcript.clone());
            }
            continue;
        }
        let Some(input) = inputs.iter().find(|input| &input.id == draft) else {
            continue;
        };
        if let Some(author) = &input.author {
            sources.insert(draft.clone(), author.clone());
        }
        if let Some(transcript) = &input.transcript {
            transcripts.insert(draft.clone(), transcript.clone());
        }
    }
    // Whatever else the record held is kept, so no value it carried is lost.
    for (draft, source) in held_sources.into_iter().flatten() {
        sources
            .entry(draft.clone())
            .or_insert_with(|| source.clone());
    }
    for (draft, transcript) in held_transcripts.into_iter().flatten() {
        transcripts
            .entry(draft.clone())
            .or_insert_with(|| transcript.clone());
    }
    (sources, transcripts)
}

/// A ticket record's own sources, as an evidence comment's `sources` holds them.
fn record_sources(
    state: &BatchState,
    record: &crate::formats::ticket::TicketRecord,
) -> serde_json::Value {
    let (draft_sources, transcripts) = draft_fields(
        &state.inputs,
        &record.drafts,
        record.draft_sources.as_ref(),
        record.transcripts.as_ref(),
    );
    serde_json::json!({
        "host": record.host,
        "basis": record.basis,
        "drafts": record.drafts,
        "witnesses": record.witnesses.clone().unwrap_or_default(),
        "draft_sources": draft_sources,
        "transcripts": transcripts,
    })
}

/// This batch's evidence comment on `read`'s item about `root_cause`: `parts` (`evidence`,
/// `bears_on`, `question`, `sources`) rendered through `comment_templates.evidence`, then
/// the marker.
fn evidence_comment(
    batch: &Batch<'_>,
    read: &Read,
    root_cause: &str,
    parts: &serde_json::Value,
) -> Result<String, Error> {
    let config = batch.config;
    let kind_name = decide::item_record(batch, read)
        .and_then(|record| record.kind)
        .unwrap_or_else(|| config.default_kind.clone());
    let kind = batch
        .kind(&kind_name)
        .or_else(|| batch.kind(&config.default_kind))
        .ok_or_else(|| Error::Refused(format!("the kind `{kind_name}` is not configured")))?;
    let destination = read
        .item
        .id
        .split_once(':')
        .map_or(config.destination.as_str(), |(source, _)| source);
    let mut comment = parts.clone();
    comment["batch"] = serde_json::Value::from(batch.batch.as_str());
    comment["root_cause"] = serde_json::Value::from(root_cause);
    let marker = CommentMarker {
        batch: batch.batch.clone(),
        root_cause: root_cause.to_owned(),
        reply: None,
        groom: None,
        evidence: None,
    };
    render::comment(
        &Common {
            config,
            kind,
            batch: &batch.batch,
            destination,
        },
        &batch.evidence_template(),
        &comment,
        &marker,
    )
    .map_err(|message| Error::Refused(format!("{message}; nothing was staged")))
}

/// Render `ticket`'s destination body and projections as `publish` would, from its own facts.
fn trial_render(
    batch: &Batch<'_>,
    state: Option<&BatchState>,
    ticket: &TicketFile,
    kind: &crate::config::Kind,
    destination: &str,
) -> Result<String, String> {
    let mut record = ticket
        .record
        .clone()
        .ok_or_else(|| "the ticket's record does not read".to_owned())?;
    let estimate = ticket::estimate(
        batch.config,
        &batch.estimate_line(),
        kind,
        record.impact.as_ref(),
        &ticket.body,
        record.frequency,
        1,
    )?;
    record.priority_estimate = estimate.level;
    let (sources, transcripts) = draft_fields(
        state.map_or(&[], |state| state.inputs.as_slice()),
        &record.drafts,
        record.draft_sources.as_ref(),
        record.transcripts.as_ref(),
    );
    record.draft_sources = (!sources.is_empty()).then_some(sources);
    record.transcripts = (!transcripts.is_empty()).then_some(transcripts);
    decide::rendered(batch, ticket, kind, destination, &mut record, &estimate)
}

/// The store operations a tool's destination reads made, and what the governor did for them.
#[derive(Default)]
struct Asked {
    operations: Vec<crate::store::StoreOperation>,
    governed: Governed,
}

impl Asked {
    fn extend(&mut self, later: Self) {
        self.operations.extend(later.operations);
        self.governed = std::mem::take(&mut self.governed).and(later.governed);
    }
}
