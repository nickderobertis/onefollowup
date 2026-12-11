//! Grooming across boards: every board a follow-up ticket may live on is listed — the
//! destination, each board onetaskgraph's routes send its items to, each kind's destination and
//! the boards its routes reach, and the `ticket_sources` a person moves tickets to — each once,
//! and groomed as the destination is: selected, verified, closed when fixed and recorded on its
//! own board. A configuration that routes nowhere and names no `ticket_sources` lists the
//! destination alone, with the store calls it made before boards were listed.

use serde_json::{Value, json};

use super::world::{DESTINATION, NAMESPACE, Runner, World, filed_body, filed_record, verdict_on};

const WIDGETS: &str = "github.com/example/widgets";
const LEDGER: &str = "github.com/example/ledger";
/// The batch every filed ticket of these journeys records as its owner.
pub const FILED_BY: &str = "nightly-2026-11-01";
/// The host every filed ticket of these journeys records, and the world's `host_label`.
pub const HOST: &str = "groom-host";

/// The answering agent of the comment pass, as a shell script `answer-batch <batch> <feedback>
/// <snapshot>`: it records its arguments and standard input under `calls/<pid>/`, then for each
/// comment its feedback file quotes, in order, posts the reply the file shapes on the comment's
/// item — on whichever board it is — and records it in the account.
/// Where `edit` names a line of the ticket's file, it replaces it with `edit`'s second part: a
/// ticket change settle writes.
pub fn answering_agent(world: &World, edit: Option<(&str, &str)>) {
    let root = super::world::shell_path(&world.root);
    let change = edit.map_or_else(String::new, |(from, to)| {
        format!(
            r#"  ticket=$(sed -n 's/^- Its ticket: `\(.*\)`$/\1/p' "$fb" | sed -n "${{n}}p")
  sed 's/^{from}$/{to}/' "$ticket" > "$ticket.edited" && mv "$ticket.edited" "$ticket"
"#
        )
    });
    world.script(
        "answer-batch",
        &format!(
            r#"call="{root}/calls/$$"
mkdir -p "$call"
printf '%s\n' "$@" > "$call/args"
cat > "$call/stdin"
fb="$2"
stem=$(basename "$fb" .md)
work="{root}/tmp/$stem"
mkdir -p "$work"
sed -n 's/^<!-- {NAMESPACE}:follow-up-quoted issue="\([^"]*\)" comment="\([^"]*\)".*/\1 \2/p' "$fb" > "$work/quoted"
sed -n 's/^- Reply opening: `\(.*\)`$/\1/p' "$fb" > "$work/openings"
sed -n 's/^- Marker if it does not: `\(.*\)`$/\1/p' "$fb" > "$work/markers"
at=$(date -u +%Y-%m-%dT%H:%M:%SZ)
n=0
responses=
while read -r issue id; do
  n=$((n+1))
  opening=$(sed -n "${{n}}p" "$work/openings")
  marker=$(sed -n "${{n}}p" "$work/markers")
  board=${{issue%%:*}}
  native=${{issue#*:}}
  printf '\n<!-- onetaskgraph:comment id="%s-reply-%s" author="follow-up-agent" created_at="%s" updated_at="%s" -->\n### follow-up-agent — %s\n\n%s\n\nThe ticket stands as written.\n\n%s\n\n<!-- /onetaskgraph:comment -->\n' "$id" "$stem" "$at" "$at" "$at" "$opening" "$marker" >> "{root}/$board-root/tasks/$native.md"
{change}  [ -n "$responses" ] && responses="$responses, "
  responses="$responses{{\"comment\": \"$id\", \"issue\": \"$issue\", \"action\": \"Read the ticket against the comment.\", \"reply\": \"$id-reply-$stem\", \"reply_url\": null, \"reply_fallback\": null, \"verdict\": \"does-not-confirm\"}}"
done < "$work/quoted"
printf '{{"schema": 3, "run": "%s", "feedback": "%s.md", "responses": [%s]}}\n' "$1" "$stem" "$responses" > "$(dirname "$fb")/$stem.responses.json""#
        ),
    );
}

/// The `comments.launch_command` running [`answering_agent`].
pub const LAUNCH: &str =
    "comments:\n  launch_command: [answer-batch, '{batch}', '{feedback}', '{snapshot}']\n";

/// File a ticket about `cause` on `board` as `id`, at `status`, about `repository`.
pub fn filed(world: &World, item: &str, status: &str, repository: &str, cause: &str, body: &str) {
    let (board, id) = item.split_once(':').expect("a qualified id");
    world.board_ticket(
        board,
        id,
        &format!("widgets: {cause}"),
        status,
        &[repository],
        body,
        Some(&filed_record(FILED_BY, cause, repository, HOST)),
    );
}

/// Each listed board `groom prepare` reported, as `(source, open, not_filed, selected)`.
pub fn sources(printed: &Value) -> Vec<(String, u64, u64, u64)> {
    printed["sources"]
        .as_array()
        .expect("sources")
        .iter()
        .map(|one| {
            (
                one["source"].as_str().expect("a source").to_owned(),
                one["open"].as_u64().expect("open"),
                one["not_filed"].as_u64().expect("not_filed"),
                one["selected"].as_u64().expect("selected"),
            )
        })
        .collect()
}

/// The board of every shard of `batch` holds every ticket of it, each shard one board's.
pub fn one_board_per_shard(world: &World, batch: &str) -> Vec<String> {
    let mut boards = Vec::new();
    for shard in world.batch_record(batch)["shards"]
        .as_array()
        .expect("shards")
    {
        let source = shard["source"].as_str().expect("a source");
        for ticket in shard["tickets"].as_array().expect("tickets") {
            let ticket = ticket.as_str().expect("an id");
            assert!(
                ticket.starts_with(&format!("{source}:")),
                "shard {} of {source} holds {ticket}",
                shard["shard"]
            );
        }
        boards.push(source.to_owned());
    }
    boards
}

/// The store operations a verb printed, as `(op, source)`.
pub fn operations(printed: &Value) -> Vec<(String, String)> {
    printed["store_operations"]
        .as_array()
        .map(|all| {
            all.iter()
                .map(|one| {
                    (
                        one["op"].as_str().expect("an op").to_owned(),
                        one["source"].as_str().expect("a source").to_owned(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A destination routing `LEDGER`'s tickets to `routed`, and `accepted` named in
/// `ticket_sources`: each holding a filed ticket, and the routed board a fixed one. Prepare lists
/// and selects on all three and reports each in `sources`; publish closes the fixed ticket on the
/// routed board and records its `groom` record there.
#[allow(
    clippy::too_many_lines,
    reason = "three boards filed, then one pass prepared, checked and published over them"
)]
pub fn routed_and_moved_tickets_are_groomed_on_their_own_boards(runner: &dyn Runner) {
    let world = World::new();
    world.boards(
        "    routes:\n      - repositories: [\"github.com/example/ledger\"]\n        to: routed\n",
        "  routed:\n    plugin: local-md\n    config:\n      root: routed-root\n  accepted:\n    plugin: local-md\n    config:\n      root: accepted-root\n",
        &format!("host_label: {HOST}\nticket_sources: [accepted]\n"),
    );
    world.repository(WIDGETS, &[("src/a.rs", "a\n")]);
    world.repository(LEDGER, &[("src/close.rs", "close\n")]);
    let fix = world.commit(
        LEDGER,
        &[("src/close.rs", "close fixed\n")],
        "fix the close",
    );
    world.ticket(
        "d-keep",
        "widgets: the zoom slider skips a step",
        "backlog",
        &[WIDGETS],
        "The slider skips.",
    );
    filed(
        &world,
        "routed:r-fixed",
        "backlog",
        LEDGER,
        "the-close-double-counts",
        "The ledger close double-counts refunds.",
    );
    filed(
        &world,
        "routed:r-keep",
        "backlog",
        LEDGER,
        "the-close-rounds-twice",
        "The ledger close rounds twice.",
    );
    filed(
        &world,
        "accepted:a-moved",
        "todo",
        WIDGETS,
        "the-export-drops-unicode",
        "A person moved this ticket here when they accepted it.",
    );

    let dry = world.json(runner, 0, &["groom", "prepare", "--dry-run"]);
    let expected = vec![
        (DESTINATION.to_owned(), 1, 0, 1),
        ("routed".to_owned(), 2, 0, 2),
        ("accepted".to_owned(), 1, 0, 1),
    ];
    assert_eq!(sources(&dry), expected, "{dry:#}");
    let prepared = world.json(runner, 0, &["groom", "prepare"]);
    assert_eq!(sources(&prepared), expected, "{prepared:#}");
    assert_eq!(prepared["selected"], 4, "{prepared:#}");
    assert_eq!(
        operations(&prepared),
        [
            ("list", DESTINATION),
            ("list", "routed"),
            ("list", "accepted"),
            ("comments-since", DESTINATION),
            ("comments-since", "routed"),
            ("comments-since", "accepted"),
            ("read", DESTINATION),
            ("read", "routed"),
            ("read", "accepted"),
        ]
        .map(|(op, source)| (op.to_owned(), source.to_owned())),
        "one listing and one comments-since read per board, then the one batched read across \
         them, which the store counts once per board it reads"
    );
    let batch = prepared["batch"].as_str().expect("a batch").to_owned();
    assert_eq!(
        one_board_per_shard(&world, &batch),
        [DESTINATION, "routed", "accepted"],
        "each board's tickets in shards of their own"
    );
    let mut selected = world.selected(&batch);
    selected.sort();
    assert_eq!(
        selected,
        [
            "accepted:a-moved",
            "followups:d-keep",
            "routed:r-fixed",
            "routed:r-keep"
        ]
    );
    world.verdicts_on(&batch, |item| match item {
        "routed:r-fixed" => verdict_on(item, "fixed", Some(&fix), &["src/close.rs"], None),
        _ => verdict_on(item, "keep", None, &["src/a.rs"], None),
    });
    let checked = world.json(runner, 0, &["groom", "check", "--batch", &batch]);
    assert_eq!(checked["problems"], json!([]), "{checked:#}");
    assert_eq!(checked["plan"]["fixed"][0]["ticket"], "routed:r-fixed");

    let published = world.json(runner, 0, &["groom", "publish", "--batch", &batch]);
    assert_eq!(published["mismatched"], json!([]), "{published:#}");
    assert_eq!(world.status_of("routed:r-fixed"), "done");
    let record = world
        .groom_record_of("routed:r-fixed")
        .expect("the routed board's ticket holds its groom record");
    assert_eq!(record["batch"], batch.as_str());
    assert_eq!(record["verdict"], "fixed");
    assert_eq!(record["repository"], LEDGER);
    let comments = world.comments_of("routed:r-fixed");
    assert_eq!(comments.len(), 1, "its evidence comment: {comments:?}");
    for kept in ["routed:r-keep", "accepted:a-moved", "followups:d-keep"] {
        assert_eq!(
            world.groom_record_of(kept).expect("a record")["verdict"],
            "keep",
            "{kept}"
        );
    }
    assert_eq!(world.status_of("accepted:a-moved"), "todo");
    assert_eq!(
        operations(&published),
        [
            ("read", "routed"),
            ("update-many", "routed"),
            ("update-many", DESTINATION),
            ("update-many", "accepted"),
            ("comment-add-many", "routed"),
            ("read", "accepted"),
            ("read", DESTINATION),
            ("read", "routed"),
        ]
        .map(|(op, source)| (op.to_owned(), source.to_owned())),
        "the status read, one update-many per board written before any comment, and the \
         read-back across boards"
    );

    // Straight after: a pass with nothing changed, then the batch's publish once more.
    let again = world.json(runner, 0, &["groom", "prepare"]);
    assert_eq!(
        again["selected"], 0,
        "nothing changed selects nothing: {again:#}"
    );
    let republished = world.json(runner, 0, &["groom", "publish", "--batch", &batch]);
    assert_eq!(republished["mismatched"], json!([]), "{republished:#}");
    let journey = "grooming-across-boards";
    runner.breakdown(
        FULL_PASS,
        journey,
        &beyond_the_first(&[
            ("prepare", &prepared),
            ("check", &checked),
            ("publish", &published),
        ]),
    );
    runner.breakdown(
        REPEAT_PASS,
        journey,
        &beyond_the_first(&[("prepare", &again), ("publish again", &republished)]),
    );
}

/// The budget of one grooming pass's store operations, which [`Runner::breakdown`] adds to.
const FULL_PASS: &str = "groom-pass-store-operations";
/// The budget of a repeat grooming pass's store operations.
const REPEAT_PASS: &str = "groom-repeat-pass-store-operations";

/// What each board beyond the destination added to the verbs `printed`: its store operations,
/// counted and named per board.
fn beyond_the_first(printed: &[(&str, &Value)]) -> String {
    let mut boards: Vec<(String, Vec<String>)> = Vec::new();
    for (verb, printed) in printed {
        for (op, source) in operations(printed) {
            if source == DESTINATION {
                continue;
            }
            let named = format!("{verb}: {op}");
            match boards.iter_mut().find(|(board, _)| *board == source) {
                Some((_, ops)) => ops.push(named),
                None => boards.push((source, vec![named])),
            }
        }
    }
    let each = boards
        .iter()
        .map(|(board, ops)| format!("`{board}` adds {} ({})", ops.len(), ops.join(", ")))
        .collect::<Vec<_>>()
        .join("; ");
    format!(
        "store operations each board beyond the first adds, the destination routing one \
         repository to `routed` and `accepted` named in `ticket_sources`: {each}"
    )
}

/// A kind whose `destination` is a board of its own, `bugs`, routing `LEDGER`'s tickets on to
/// `bugs-routed`, reachable only through those routes: prepare lists each board once and selects
/// a filed ticket on both, publish closes a fixed one on both and records each there, and
/// `comments answer` answers and settles a person's comment on a ticket of each.
#[allow(
    clippy::too_many_lines,
    reason = "a kind's two boards groomed, then their comments answered"
)]
pub fn a_kinds_destination_and_its_routed_board_are_groomed_and_answered(runner: &dyn Runner) {
    let world = World::new();
    world.boards(
        "",
        "  bugs:\n    plugin: local-md\n    config:\n      root: bugs-root\n    routes:\n      - repositories: [\"github.com/example/ledger\"]\n        to: bugs-routed\n  bugs-routed:\n    plugin: local-md\n    config:\n      root: bugs-routed-root\n",
        &format!(
            "host_label: {HOST}\n{LAUNCH}kinds:\n  - name: root-cause\n    description: One root cause.\n    duplicates: agent\n    priority: {{model: estimate}}\n    initial_status: proposal\n    render_template: builtin:ticket-render.md.j2\n    evidence_section: Evidence\n    checks: [headings, title, impact]\n  - name: bug\n    description: One bug.\n    duplicates: agent\n    priority: {{model: estimate}}\n    initial_status: proposal\n    destination: bugs\n    render_template: builtin:ticket-render.md.j2\n    evidence_section: Evidence\n    checks: [headings, title, impact]\n"
        ),
    );
    answering_agent(&world, None);
    world.repository(WIDGETS, &[("src/a.rs", "a\n")]);
    world.repository(LEDGER, &[("src/close.rs", "close\n")]);
    let widgets_fix = world.commit(WIDGETS, &[("src/a.rs", "a fixed\n")], "fix a");
    let ledger_fix = world.commit(
        LEDGER,
        &[("src/close.rs", "close fixed\n")],
        "fix the close",
    );
    for (item, repository, cause) in [
        ("bugs:b-fixed", WIDGETS, "the-save-loses-size"),
        ("bugs:b-open", WIDGETS, "the-toolbar-flickers"),
        ("bugs-routed:x-fixed", LEDGER, "the-close-double-counts"),
        ("bugs-routed:x-open", LEDGER, "the-close-rounds-twice"),
    ] {
        filed(
            &world,
            item,
            "backlog",
            repository,
            cause,
            &filed_body(cause, "Seen once."),
        );
    }

    let prepared = world.json(runner, 0, &["groom", "prepare"]);
    assert_eq!(
        sources(&prepared),
        [
            (DESTINATION.to_owned(), 0, 0, 0),
            ("bugs".to_owned(), 2, 0, 2),
            ("bugs-routed".to_owned(), 2, 0, 2),
        ],
        "each board once, the kind's destination before the board its routes reach: {prepared:#}"
    );
    let batch = prepared["batch"].as_str().expect("a batch").to_owned();
    assert_eq!(one_board_per_shard(&world, &batch), ["bugs", "bugs-routed"]);
    world.verdicts_on(&batch, |item| match item {
        "bugs:b-fixed" => verdict_on(item, "fixed", Some(&widgets_fix), &["src/a.rs"], None),
        "bugs-routed:x-fixed" => {
            verdict_on(item, "fixed", Some(&ledger_fix), &["src/close.rs"], None)
        }
        _ => verdict_on(item, "keep", None, &["src/a.rs"], None),
    });
    let checked = world.json(runner, 0, &["groom", "check", "--batch", &batch]);
    assert_eq!(checked["problems"], json!([]), "{checked:#}");
    let published = world.json(runner, 0, &["groom", "publish", "--batch", &batch]);
    assert_eq!(published["mismatched"], json!([]), "{published:#}");
    for fixed in ["bugs:b-fixed", "bugs-routed:x-fixed"] {
        assert_eq!(world.status_of(fixed), "done", "{fixed}");
        assert_eq!(
            world.groom_record_of(fixed).expect("a record")["batch"],
            batch.as_str(),
            "{fixed}"
        );
    }

    for (item, comment) in [
        ("bugs:b-open", "20261101T100000Z-1"),
        ("bugs-routed:x-open", "20261101T101000Z-1"),
    ] {
        world.comment_on(
            item,
            comment,
            "2026-11-01T10:00:00Z",
            "Is this still happening on 2.3?",
        );
    }
    let answered = world.json(runner, 0, &["comments", "answer"]);
    assert_eq!(
        answered["failed"].as_array().map_or(0, Vec::len),
        0,
        "{answered:#}"
    );
    assert_eq!(answered["unanswered"], json!([]), "{answered:#}");
    let settled = answered["settled"]["settled"].as_array().expect("settled");
    assert_eq!(settled.len(), 1, "one batch owns both: {answered:#}");
    assert_eq!(settled[0]["batch"], FILED_BY);
    assert_eq!(
        settled[0]["verified"], 2,
        "both replies verified: {answered:#}"
    );
    for item in ["bugs:b-open", "bugs-routed:x-open"] {
        let replies = world
            .comments_of(item)
            .into_iter()
            .filter(|body| body.contains("kind=\"reply\""))
            .count();
        assert_eq!(replies, 1, "{item}'s comment is answered once");
    }
    // Both boards' watermarks moved: a second pass lists neither comment again.
    let again = world.json(runner, 0, &["comments", "gather", "--dry-run"]);
    assert_eq!(again["selected"], json!({}), "{again:#}");
}

/// A configuration whose destination routes nowhere and that names no `ticket_sources` lists
/// the destination alone, with the store calls grooming made before it listed boards.
pub fn nothing_configured_lists_only_the_destination(runner: &dyn Runner) {
    let world = World::new();
    world.repository(WIDGETS, &[("src/a.rs", "a\n")]);
    world.ticket(
        "only",
        "widgets: the zoom slider skips a step",
        "backlog",
        &[WIDGETS],
        "The slider skips.",
    );
    let prepared = world.json(runner, 0, &["groom", "prepare"]);
    assert_eq!(
        sources(&prepared),
        [(DESTINATION.to_owned(), 1, 0, 1)],
        "{prepared:#}"
    );
    assert_eq!(
        operations(&prepared),
        [
            ("list", DESTINATION),
            ("comments-since", DESTINATION),
            ("read", DESTINATION),
        ]
        .map(|(op, source)| (op.to_owned(), source.to_owned()))
    );
    let batch = prepared["batch"].as_str().expect("a batch");
    let record = world.batch_record(batch);
    assert_eq!(
        record["boards"],
        json!([{"source": DESTINATION, "group": "shared",
                "snapshot": world.batch(batch).join("snapshot.json").display().to_string()}])
    );
    assert!(world.batch(batch).join("snapshot.json").is_file());
}

/// Rewrite the item `item`'s follow-up metadata onto one line — as another tool might leave it —
/// which local-md refuses to set a key of: every write to it is refused until a person tidies it
/// back ([`tidy`]).
fn inline_metadata(world: &World, item: &str) {
    let (board, id) = item.split_once(':').expect("a qualified id");
    let text = world.item_text(item);
    let from = format!("metadata:\n  {NAMESPACE}.follow-up: ");
    assert!(text.contains(&from), "{item} holds its record: {text}");
    let (head, rest) = text.split_once(&from).expect("the record");
    let (record, tail) = rest.split_once('\n').expect("a line");
    std::fs::write(
        world.board_path(board, id),
        format!("{head}metadata: {{{NAMESPACE}.follow-up: {record}}}\n{tail}"),
    )
    .expect("edited");
}

/// Undo [`inline_metadata`], as a person tidying the item would.
fn tidy(world: &World, item: &str) {
    let (board, id) = item.split_once(':').expect("a qualified id");
    let text = world.item_text(item);
    let from = format!("metadata: {{{NAMESPACE}.follow-up: ");
    let (head, rest) = text.split_once(&from).expect("the one-line record");
    // The record is JSON on one line; the flow mapping's own `}` closes that line.
    let (record, tail) = rest
        .split_once("}\n")
        .expect("the one-line record ends its line");
    std::fs::write(
        world.board_path(board, id),
        format!("{head}metadata:\n  {NAMESPACE}.follow-up: {record}\n{tail}"),
    )
    .expect("tidied");
}

/// A destination routing `LEDGER`'s tickets to `routed`, where the routed board refuses the
/// fold writes publish sends it: the destination's close still lands with its evidence comment,
/// the folded tickets are neither closed nor commented on — so no ticket carries a comment about
/// a close that was never receipted, the survivor's consolidation included — and once a person
/// tidies them the re-run sends only the routed board's writes and then the comments still owed.
#[allow(
    clippy::too_many_lines,
    reason = "a publish refused on one of two boards, then its re-run"
)]
pub fn a_board_refusing_its_writes_stops_no_other_board(runner: &dyn Runner) {
    const FOLDED: [&str; 2] = ["routed:r-dup", "routed:r-also"];
    let world = World::new();
    world.boards(
        "    routes:\n      - repositories: [\"github.com/example/ledger\"]\n        to: routed\n",
        "  routed:\n    plugin: local-md\n    config:\n      root: routed-root\n",
        &format!("host_label: {HOST}\n"),
    );
    world.repository(WIDGETS, &[("src/a.rs", "a\n")]);
    world.repository(LEDGER, &[("src/close.rs", "close\n")]);
    let fix = world.commit(WIDGETS, &[("src/a.rs", "a fixed\n")], "fix a");
    world.ticket(
        "d-fixed",
        "widgets: the save loses the size",
        "backlog",
        &[WIDGETS],
        "Seen once.",
    );
    // The survivor is at Todo, which a fold never closes, so the cluster folds into it.
    for (item, status, cause) in [
        ("routed:r-surv", "todo", "the-close-double-counts"),
        ("routed:r-dup", "backlog", "the-close-counts-refunds-twice"),
        ("routed:r-also", "backlog", "the-close-repeats-refunds"),
    ] {
        filed(
            &world,
            item,
            status,
            LEDGER,
            cause,
            &filed_body(cause, "Seen once."),
        );
    }
    let prepared = world.json(runner, 0, &["groom", "prepare"]);
    let batch = prepared["batch"].as_str().expect("a batch").to_owned();
    world.verdicts_on(&batch, |item| match item {
        "followups:d-fixed" => verdict_on(item, "fixed", Some(&fix), &["src/a.rs"], None),
        "routed:r-dup" | "routed:r-also" => {
            verdict_on(item, "keep", None, &["src/close.rs"], Some("routed:r-surv"))
        }
        _ => verdict_on(item, "keep", None, &["src/close.rs"], None),
    });
    let checked = world.json(runner, 0, &["groom", "check", "--batch", &batch]);
    assert_eq!(checked["problems"], json!([]), "{checked:#}");
    let mut folded: Vec<&str> = checked["plan"]["duplicates"]
        .as_array()
        .expect("duplicates")
        .iter()
        .map(|entry| entry["ticket"].as_str().expect("an id"))
        .collect();
    folded.sort_unstable();
    assert_eq!(folded, ["routed:r-also", "routed:r-dup"], "{checked:#}");
    // A plan.json edited to fold across boards is refused, and kept, until corrected.
    let plan_path = world.batch(&batch).join("plan.json");
    let saved = std::fs::read_to_string(&plan_path).expect("the plan");
    let mut edited: Value = serde_json::from_str(&saved).expect("JSON");
    for entry in edited["plan"]["duplicates"]
        .as_array_mut()
        .expect("duplicates")
    {
        entry["duplicate_of"] = json!("followups:d-fixed");
    }
    std::fs::write(&plan_path, edited.to_string()).expect("the plan edited");
    let across = world.json(runner, 2, &["groom", "check", "--batch", &batch]);
    let named: Vec<String> = across["problems"]
        .as_array()
        .expect("problems")
        .iter()
        .filter(|one| one["rule"] == "duplicate-across-boards")
        .map(Value::to_string)
        .collect();
    assert_eq!(named.len(), 2, "{across:#}");
    assert!(
        named
            .iter()
            .all(|one| one.contains("followups:d-fixed") && one.contains("routed:r-")),
        "each refusal names both tickets: {named:?}"
    );
    std::fs::write(&plan_path, &saved).expect("the plan corrected");
    let checked = world.json(runner, 0, &["groom", "check", "--batch", &batch]);
    assert_eq!(checked["problems"], json!([]), "{checked:#}");

    for item in FOLDED {
        inline_metadata(&world, item);
    }
    let refused = world.json(runner, 1, &["groom", "publish", "--batch", &batch]);
    assert_eq!(world.status_of("followups:d-fixed"), "done");
    assert_eq!(
        world.comments_of("followups:d-fixed").len(),
        1,
        "the destination's close and its evidence comment land"
    );
    for item in FOLDED {
        assert_eq!(
            world.status_of(item),
            "backlog",
            "{item}'s fold was refused"
        );
        assert!(
            world.comments_of(item).is_empty(),
            "{item} carries no comment about a close never receipted"
        );
    }
    assert!(
        world.comments_of("routed:r-surv").is_empty(),
        "the survivor's comment waits for its duplicates' closes"
    );
    let ops = operations(&refused);
    for written in [DESTINATION, "routed"] {
        assert!(
            ops.contains(&("update-many".to_owned(), written.to_owned())),
            "{written}'s writes were sent: {ops:?}"
        );
    }
    assert!(
        !ops.contains(&("comment-add-many".to_owned(), "routed".to_owned())),
        "no comment is sent to the routed board: {ops:?}"
    );
    let markdown =
        std::fs::read_to_string(refused["report"].as_str().expect("a path")).expect("report.md");
    assert!(
        markdown.contains("## Failed")
            && FOLDED
                .iter()
                .all(|item| markdown.contains(&format!("`{item}`"))),
        "{markdown}"
    );

    for item in FOLDED {
        tidy(&world, item);
    }
    let published = world.json(runner, 0, &["groom", "publish", "--batch", &batch]);
    assert_eq!(published["mismatched"], json!([]), "{published:#}");
    let ops = operations(&published);
    assert!(
        !ops.contains(&("update-many".to_owned(), DESTINATION.to_owned()))
            && !ops.contains(&("comment-add-many".to_owned(), DESTINATION.to_owned())),
        "the destination's receipted writes and comment are not sent again: {ops:?}"
    );
    assert!(
        ops.contains(&("update-many".to_owned(), "routed".to_owned())),
        "{ops:?}"
    );
    assert_eq!(
        world.comments_of("followups:d-fixed").len(),
        1,
        "the destination's comment is not posted again"
    );
    for item in FOLDED {
        assert_eq!(world.status_of(item), "cancelled", "{item}");
        assert_eq!(world.comments_of(item).len(), 1, "{item}'s comment, once");
    }
    let survivor = world.comments_of("routed:r-surv");
    assert_eq!(survivor.len(), 1, "{survivor:?}");
    for item in FOLDED {
        assert!(survivor[0].contains(item), "{}", survivor[0]);
    }
}
