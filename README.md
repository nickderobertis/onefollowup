# onefollowup

The follow-up loop for any orchestrator repository: record what a run noticed but could
not fix as a **draft**, verify the drafts, file **one ticket per root cause** on the
destination its team watches, and answer people's comments on those tickets. Every store
access goes through [onetaskgraph](https://github.com/nickderobertis/onetaskgraph), so a
destination is any source onetaskgraph serves (a local Markdown folder, GitHub Projects,
Linear) and onefollowup holds no client of its own.

It ships as a CLI and a Rust library with the same surface. **v1 lands the contract**: every
verb, the configuration file and the record formats. The verify loop, the comment pass,
`config show` and `kinds` are implemented; `statuses` parses its arguments and refuses with
exit 2 and `not implemented in this release` until the release that implements it.

## Install

```sh
uv tool install onefollowup-cli      # or: pip install onefollowup-cli
npm install -g onefollowup-cli
cargo install onefollowup --locked
```

The PyPI and npm packages carry the prebuilt `onefollowup` executable alone (Linux x86_64
and arm64, macOS arm64, Windows x86_64); there is no Python or JavaScript API. The Rust
library is the `onefollowup` crate.

## Commands

| Command | What it does |
|---|---|
| `draft --batch <ID> --title <T> --repository <ORIGIN> [--path <P>]... [--author <LABEL>] [--stamp <KEY=VALUE>]... [--asset <PATH>]...` | Record one draft; its body is read from stdin. Filed under the batch's drafts project, `<drafts_source>:<batch>`; see Private drafts, below. Each `--asset` is a file the draft carries, which its body references by the file's name, an image as `![alt](./<name>)` (Ticket images, below). |
| `snapshot --batch <ID> [--alias <ID>]...` | Run `prepare`'s input-set step alone — the drafts search for the batch and its aliases, and the `batch_preparing` hook — and say whether the batch holds anything to verify: `empty` is `true` exactly when the input set holds no draft and no hook input. It reads no destination and renders no task. An empty batch leaves no working file; a non-empty first pass is saved as the batch's state, which the next `prepare` continues without running the hook again. A pass stays open until no publish of it is unresolved: none yet, or one with a write `settle` has not closed out (`settle`, below). An earlier release's publish marked settled whose writes `pending.json` still holds as `unknown` for the batch is unresolved too, so such a batch is continued and its writes resumed. Continuing an open pass, it runs the drafts search again, over the batch, its recorded aliases and any the call names, adds each draft the saved input set does not hold after the inputs already there, and saves the grown set, which the next `prepare` continues; it runs no hook again and discards no unresolved write. After a settled pass it reports the new pass's input set but saves nothing, so the next `prepare` opens that pass itself, running the hook and the drafts search again. Prints `{"schema_version": 1, "batch", "drafts", "inputs", "empty", "store_operations"}`. |
| `prepare --batch <ID> [--alias <ID>]... [--unanswered]` | Snapshot the batch's inputs (its drafts and the `batch_preparing` hook's inputs), make its destination reads in one batched search per source searched — each input's duplicate queries going only to the source a ticket about it would land in (Duplicate candidates, below) — and one comments read per source, sources on different allowances side by side (The quota governor, below) — under relations, also one `task relations` read of the tickets found and one read of the tickets at their edges' other ends — and write the verifying agent's task, each input's duplicate candidates rendered in it; it continues an open pass — one `snapshot` opened, or one with a publish still unresolved, a write withheld because another host owns its ticket included — by searching for newly recorded drafts and adding them to its saved input set, running no hook again and keeping its answers and unresolved writes. Continuing an open pass, it also reads the ticket of each re-estimate still to send, which the next `publish` estimates from, and screens each unresolved write of its publishes against the public boundary (Recovering refused writes, below) and lists each the boundary refuses, and each an earlier publish recorded `boundary-refused`, under the task's "Writes awaiting a rewrite", with the destination it lands on, where the boundary stopped, the private terms found and how to rewrite it. A source that cannot be searched or read fails it, naming the source, with nothing prepared: what it holds could be a duplicate. It reports each phase's progress on stderr (Progress, below). Prints `{"schema_version": 1, "batch", "drafts", "inputs", "answers", "task_template"}`, with `absent_targets` and `missing_links` when there are any (Relations, below), `duplicate_searches` under a kind whose duplicates the agent judges, and `rewrites` — each listed write as `check`'s `refused` names one — when there are any. |
| `ticket validate --batch <ID> <TICKET>` | Hold one ticket to the rules; `absent_targets` names each edge its fields derive whose target does not exist. |
| `ticket board-status --batch <ID> <ITEM>` | Read one destination item's state and comments from the batch's prepared reads. |
| `ticket search --batch <ID> --ticket <TICKET> <QUERY>` | Search the destination for a ticket's duplicates. |
| `ticket copy --batch <ID> <TICKET>` | **Stage** a ticket's copy to its destination, with the images beside its ticket file that its body shows (Ticket images, below). |
| `ticket comment --batch <ID> (--item <ITEM> \| --field <NAME=VALUE>...) [--root-cause <RC>] [--sources-file <F>] [--bears-on-file <F>] [--question-file <F>]` | **Stage** the batch's evidence comment (read from stdin) on an item; given the declared fields observed, on the most specific existing ticket they name. The root cause defaults to the item's own. `--sources-file` is one JSON object of exactly `host`, `basis`, `drafts` and `witnesses`, validated as a ticket record's are (each draft one of the batch's inputs, each witness at the commit `basis` records); each draft's source and transcript are read from the draft. `--bears-on-file` and `--question-file` hold the paragraph saying what the evidence bears on and the question it asks. The comment is `comment_templates.evidence` rendered, then its marker (Templates, below). |
| `ticket re-estimate --batch <ID> <ITEM>` | **Stage** an item's re-estimate. |
| `ticket relate --batch <ID> --relation <NAME> --from <TICKET> --to <TICKET>` | **Stage** an edge of a relation the agent decides; a ticket is its root cause, its file, or an item the batch read. |
| `check --batch <ID>` | Hold the batch's dispositions — each that files a ticket to its input's duplicate candidates too, and one that does not settle to what its `requires` names as any — tickets, edges and staged writes to the rules before anything is written, and screen every write the next `publish` would send — the outbox's copies and comments, and each recorded write `publish` resends — against the public boundary where it lands (Private drafts, below): one `Engine::screen` per destination, each copy's ticket written to the local drafts source first, under the batch's project, as `publish` writes it (an update once it is there, so no check writes a second). An answer to an input carried from an earlier pass is accepted only as an **addition**: it names the carried disposition, that disposition requires `ticket`, its `kind` is the carried `kind`, and its `root_causes` hold every carried root cause plus at least one more; `publish` files the new root causes as it files any, and the carried entry becomes the addition. Every other answer to a carried input, one changing its kind among them, is refused as the input carrying 2 dispositions, so a settled answer is never replaced and never loses a root cause. A write makes only the reads the copy's own reference rewriting makes: each source declared private is asked only about the addresses of it the write's texts name, so a write naming none reads no board. Prints `{"schema_version": 1, "batch", "sound", "problems"}`, exiting 0 only when the batch is sound. While any problem stands it exits 1, printing the same document and naming each problem on stderr, whose last line names the batch, how many problems stand and `onefollowup check --batch <ID>` as what must pass. A write the boundary refuses or the routes leave nowhere to land, and one awaiting a rewrite, is a problem and an entry of `refused` — `{"write", "op", "ticket" or "item" and "root_cause", "lands_on", "verdict", "surface", "terms", "reason"}`, `verdict` one of `refused`, `unplaceable` and `awaiting-rewrite` — which stderr names with where it lands, its terms and its rewrite. The terms are printed on this host alone and written into no staged write, ticket or board. |
| `publish --batch <ID>` | Send the staged writes in batched store calls — under relations, the batch's edges in one `task parent set-many` and one `task link add-many` — and receipt every outcome. It first resumes what an earlier publish of the pass left unresolved: each write no receipt confirms that one batched read-back of the destination does not find, and each the store refused as a whole call (`store-refused`, which also receipts a write the source refused for the request rather than its item: its credential rejected, its rate limit hit, or the source unreachable), sent with the checked outbox's, a write in both once; no `check` is needed when the outbox is empty, since a passing one held them — and so a resumed copy whose ticket file no longer reads as that check held it (as its digest when it was first sent renders, for an earlier release's record) is withheld, receipted `unchecked`, sending none of the change until the ticket is staged again and checked. An earlier copy whose ticket the read-back finds an item for at its destination is not resent, whatever that item's content now reads, and binds the ticket to it, so no copy creates a second; a comment already on its item and a re-estimate already holding its estimate are not resent either. Before each destination's copies and each source's comments it screens them against the public boundary, in one `Engine::screen`, and sends only what the screen admits — the admitted tickets in one copy, as before, and the admitted comments in one `comment add-many`; each write refused, or left nowhere to land, is receipted `boundary-refused` and sent nowhere (Recovering refused writes, below). A screen that fails receipts its writes `store-refused`, which the next publish resends. A copy call the store refuses whole, whose tickets land on more than one source — the destination itself and each source its onetaskgraph `routes` name — is sent again within the same publish as one copy call per landing source, the destination's own tickets first, so one source's refusal keeps no other source's tickets from being filed: each resent call is receipted as any copy call is, and one refused again receipts only its own tickets `store-refused`, with that call's refusal, which the next publish resends alone. Where each ticket lands is onetaskgraph's own placement of it (`Engine::locate`, looking up no counterpart), read only then and recorded as a `locate` store operation; a call nothing refuses is sent once, as before, and so is a refused call whose tickets all land on one source or whose placement cannot be read, receipted `store-refused` and not sent again in that publish (Refused landing sources, below). A comment staged on the item and root cause of a recorded one the boundary refuses supersedes it: the rewrite is sent and the refused body never; beside a recorded comment the boundary admits, both are sent. Exits 1 having written nothing when the read-back cannot tell whether an earlier write landed. It reports each destination call's progress on stderr (Progress, below). Each ticket's copy carries the images beside its ticket file that its body shows, which a hosted destination uploads and shows (Ticket images, below). |
| `settle --batch <ID>` | While the latest answer to any input names a disposition that does not settle (`settles: false`), close nothing: exit 1, printing its document with that input in `unsettled` and naming it and the next pass on stderr, read nothing back, run no hook, retire nothing, and leave the batch open for another pass. Otherwise read back only the writes no answer confirmed, record each refused for its own item in `pending.json`, run the `batch_settled` hook, retire the batch's working files. While a recorded write is unsent, unconfirmed (no answer recorded, and the read-back failed or was incomplete), `store-refused` or awaiting a rewrite (`boundary-refused`, or a comment an earlier release recorded refused for a private repository's term), it closes out nothing: it exits 1, still printing its document with `needs_attention` and each such write in `unresolved`, names each and the next action on stderr — `onefollowup publish --batch <ID>`, or for a write awaiting a rewrite the rewrite path: `onefollowup prepare --batch <ID>`, the verification's rewrite, `onefollowup check` until it passes, `onefollowup publish` — runs no hook, retires nothing and leaves the publish open. |
| `comments gather [--batch <ID> \| --item <ID> \| --since <RFC3339>] [--dry-run]` | List each listed board's items whose Host field names this host (Listed boards, under Grooming below), then their comments since that board's watermark (or `--since`) in one comments-since listing per board — or every comment of the one item, on any listed board, or of every item whose Owning runs field names the batch last — with each reassigned ticket's whole history; select each comment for the batch its Owning runs field names last, name each left out and why, and write the snapshot every later step reads (The comment pass, below). `--since` is refused beside `--item` or `--batch`, with nothing gathered. A dry run still writes its snapshot, and its result carries the `launch_command` that launches exactly that snapshot. |
| `comments launches --snapshot <S>` | Claim the snapshot once and write one feedback file per batch it selected comments for — one per batch and board group when the listed boards form more than one group (The comment pass, below) — reading no destination; refused for a snapshot already launched, a dry run's older than `snapshot.launchable_for`, or one gathered before another sharing a comment was launched. |
| `comments check --feedback <F>` | Hold a feedback dispatch's response account to its snapshot, and its batch's tickets to changing only quoted issues' tickets; `sound` says whether it breaks no rule. |
| `comments settle --snapshot <S> [--launched <BATCH>=<FEEDBACK>]...` | List this host's items once per board written, verify every reply in one batched read, send every ticket change in one `update-many` per board written — each held to the board's Host and Owning runs fields, carrying a person's edit of them into the record — record what did not certainly land, or was withheld, in `pending.json`, name every comment no verified reply answers in `unanswered`, and move the watermark (The comment pass, below). Without `--launched`, every batch the snapshot launched. |
| `comments answer [--since <RFC3339>] [--dry-run]` | The comment pass in one verb: gather exactly as `comments gather`, plan the launches exactly as `comments launches --snapshot` that snapshot, run `comments.launch_command` once per launch — each batch's, or each batch and board group's — in the launch list's order, and settle exactly as `comments settle --snapshot` that snapshot — always, so a batch whose command exits non-zero, or cannot start, does not stop the others and its comments are named in `unanswered` with why. Exits 1, still printing its document — every batch's exit status, `failed` naming every failed batch, `unanswered` — while any batch failed or any comment is unanswered, naming each on stderr. Refused (exit 2) without `comments.launch_command`, before anything is gathered. `--dry-run` writes no file at all — no snapshot, no watermark, nothing under the working directory or the temporary directory — and prints what would be gathered: the comments selected per batch, each excluded with its reason, and each that would be unanswered; it launches and settles nothing. |
| `groom prepare [--full] [--dry-run] [--shard-size <N>]` | List each listed board's open tickets with their bodies (Listed boards, under Grooming below), read every comment made or edited on them since the window start in one `comments_since` read per board, fetch a blob-less clone of each repository they name, select the tickets to verify (Grooming, below) — the built-in rules, then `groom.select_command` once per board group when configured, which only adds — read the selected tickets' comments in one batched read across boards, and write the batch under `.onefollowup/groom/<batch>/`: a snapshot of every open ticket of each board group and one task per shard of at most `--shard-size` (`groom.shard_size`) tickets of one board. Two store operations per listed board and one more: three on the destination alone; with a relation configured and an open ticket of its `to` kind, one `task relations` read and one batched read of the related tickets besides (Re-checking a cause, under Grooming below). Its result's `sources` gives each board's `open`, `not_filed` and `selected` counts. `--full` selects every open ticket; `--dry-run` runs the selection hook too and answers the same counts, makes no third read and writes nothing: the clones its counts are computed from are made in temporary storage (`TMPDIR`) and removed, so the configured clones and batches are left as they were. Nothing selected answers `"shards": []` and writes no batch, unless `expiring` (the tickets it expires under `groom.expire_after_days`, Expiry under Grooming below) is above 0; under `--dry-run`, `expiry_unread` names each ticket whose expiry only the written pass decides. |
| `groom check --batch <ID>` | Hold every shard's `verdicts.jsonl` to the verdict rules, plan the closes, duplicate folds and survivors (Grooming, below), and hold the batch's `plan.json`, as well as the plan computed, to the protection rules. With no problem standing it writes the plan to `plan.json`, what `groom publish` sends, and `plan.md` beside it, the plan as a person reads it; while any stands it exits 2, still printing its document, writes nothing and removes any `plan.md` an earlier check left. It makes no store operation. |
| `groom publish --batch <B>` | Send what the batch's passing check planned, once the batch is admitted: one batched status read across boards of the tickets to close, fold or expire, one `update-many` per board written carrying each close that read still admits, each duplicate close, each expiry with its expiry record, and every verified ticket's `groom` record with its evidence record, and one `comment add-many` per board written of the evidence comments on the tickets shown closed, then each survivor's consolidation comment (Grooming, below). Every outcome is receipted in `receipts.json`; run again, it sends only what no receipt confirms, and on a fully receipted batch nothing. Then one batched read-back of every ticket changed, `report.md` and `report.json` in the batch directory, and every other working file retired but `plan.json`, `plan.md` and `receipts.json`. Exits 1, still printing its document, while a write the destination refused or a read-back mismatch stands. |
| `statuses` | Read the destination's statuses against the configured status roles. |
| `kinds` | Print the effective kinds, relations, dispositions and routes, as the verifying agent reads them. |
| `config show [--sources]` | Print the effective configuration as JSON; `--sources` names the layer each key came from. |

The `ticket copy|comment|re-estimate|relate` tools write nothing to the destination: they
stage into the batch's outbox, refusing what the rules refuse, and `publish` sends it.

Every verb prints a JSON document on success. Exit codes: **0** success; **1** failed while
running; **2** refused — a usage error, a refused configuration, or a verb not implemented
in this release.

### Drafts from a confidentiality domain

With `ONEHARNESS_DOMAIN` set, `draft` first runs `oneharness` from `PATH`:

```text
oneharness domain export --domain "$ONEHARNESS_DOMAIN" --kind follow-up --live-history --input - --json
```

With `ONEPIPELINE_SEALED_CONFIG` set and non-empty — onepipeline's `CONFIG_ENV`, the
absolute path of the sealed member's oneharness configuration — the command also gets
`--config "$ONEPIPELINE_SEALED_CONFIG"`, so the draft is screened against the domain that
configuration declares, not one discovered from the working directory. Unset or empty, the
command is exactly as above.

The domain must declare checks for the `follow-up` export kind. Stdin is oneharness's
export input document `{"content": {...}}`, whose `content` holds `title`, `text` and
`fields`: the resolved record's repository, paths, branch, head, author node or member,
run_id and batch id (`run`), when present. The verdict is read from the `--json` output. The filed title,
body and metadata are exactly those checked. `--live-history` lets oneharness add the
author's live area's sealed history ids to its checks; onefollowup never reads or
stores those ids. Domain drafts have an empty `cwd` and no transcript, session or
scratch stamp. A failed or errored export files nothing and prints only a fixed
verdict diagnostic on stderr.

Inside a sealed sandbox, `ONEPIPELINE_RELAY_SPOOL` alongside `ONEHARNESS_DOMAIN`
instead routes the draft through the engine. No configuration or store is needed.
The request is atomically renamed into `<spool>/in/<id>.json`:
`{"verb":"follow-up-draft","args":[...],"stdin":"<body>"}`. Arguments retain the
caller's content flags. Explicit `--batch`, `--author`, and stamps for `node`,
`member`, `run_id`, `transcript`, `session` or `scratch` are refused with exit 2:
the engine supplies dispatch identity. The engine files outside the sandbox through
the export check above and answers `<spool>/out/<id>.json` with `exit`, `stdout`,
and `stderr`. The caller prints only that stderr and returns that exit code.
Without `ONEHARNESS_DOMAIN`, draft behavior is unchanged.

### Ticket images

A ticket shows an image by carrying it. The image is a file beside the ticket's file,
`tasks/<batch>/tickets/<name>.png`, and the ticket's body references it by that name,
`![<alt>](./<name>.png)`; any other `./<name>` it links is carried the same way. `ticket
copy` and `check` refuse a ticket whose body references a `./` file not beside its ticket
file, naming the file, so nothing of it is staged or filed. `publish` writes the ticket to the
drafts source holding its files, and onetaskgraph's copy carries them to the destination: a
hosted destination uploads each image and files the body with the reference pointing at the
URL the upload answered, and a local-md one stores them beside the item. A ticket's files are
written when it is first published; a later pass that changes an image of a filed ticket is
refused by `publish`, naming the image, with nothing copied — put the image back as it was
filed.

A draft carries a file with `draft --asset <PATH>`, repeated for each, stored under the
file's own name beside the draft in the drafts source (`<draft file>.assets/<name>` in a
local-md one). Its body references each file it is given by that name, and every `./<name>`
it references is a file it is given; a file not referenced, two files of one name, a file that
cannot be read, and a reference to a file not given are each refused, naming the file, with
nothing written. The verifying agent carries an image a ticket shows from its draft to beside
the ticket's file. A draft from a confidentiality domain carries no file: its export check
reads its title, body and fields alone, so `--asset` is refused there.

### Private drafts

onetaskgraph decides who may read each draft: a draft about a repository the store's
`write_policy.visibility_command` does not answer `public` for — one it cannot classify
included — is private, and onetaskgraph writes a private item only to a source declared
`visibility: private` whose backend agrees. So the batch's drafts project is created private
when the drafts source is declared private, and holds drafts of either classification, each
keeping its own: a public draft under it stays public, the verify loop reads both, and a
ticket copied onto a destination keeps its own classification (a public draft's ticket lands
public). A ticket record written to a source not declared private names no draft of a
source declared private — its `drafts`, `draft_sources` and `transcripts` leave them out — as
onetaskgraph's public boundary refuses a public write whose metadata names a private record;
a later batch still finds the ticket, by its title and its root cause, and names its own
drafts. A drafts source declared public, or declaring nothing, keeps a public drafts
project, and `draft` refuses a private draft there (exit 2) naming the visibility the source
declares, with nothing written. onefollowup never declares or overrides a source's
visibility; that is the store's configuration.

Each ticket lands where its own repositories route it: a destination's onetaskgraph `routes`
send a ticket about a private repository to a source declared private, under the batch
project's counterpart there, which the copy creates once — onefollowup creates no project on a
destination itself. So one batch files its public and private tickets together, each where it
belongs. Text bound for a destination not declared private must not name a private repository,
its paths or its identifiers: while the store's boundary is active (a `write_policy`), `check`
and `publish` both screen each write against it where it lands (`onetaskgraph`'s
`Engine::screen`), so a ticket or comment naming a private term is refused at `check`, while the
verifying agent can still rewrite it, and one the policy refuses only by `publish` is withheld
there, never sent, and one refused write never blocks the rest of its copy. The terms a refusal
names come from the policy's `terms_command` and are printed on this host alone. The fix is to
rewrite the text, never to change a ticket's repositories to get it filed.

Once filed, a ticket on a source declared private stays apart there too: grooming and the comment
pass treat each listed board declared `visibility: private` as a **board group** of its own, and
no text of one group's tickets reaches another group's agent (Board groups, under Grooming below).

### Refused landing sources

onetaskgraph's copy is all-or-nothing: when any ticket of a call errors, it takes back every
write the call made — on a GitHub board it deletes the issues the call created — and fails
the call whole. Because it routes each ticket, one call's tickets can land on several sources,
so one tracker's outage, rejected credential or refused configuration would keep every other
tracker's tickets from being filed. `publish` therefore isolates a refusal to the landing
source that made it:

- A copy call nothing refuses is sent once, exactly as before: a publish that succeeds makes
  no further call and no further read.
- A copy call refused whole is asked where each of its tickets lands — onetaskgraph's own
  placement of each (`Engine::locate`, looking up no counterpart), the same question whether
  or not the store's boundary is active, recorded as a `locate` store operation. A destination
  declaring no `routes` is not asked: everything lands on it. The read writes nothing; where
  the destination files issues under the batch's project it reads that project there.
- When the tickets land on more than one source, the same publish sends each landing source's
  tickets as a copy call of its own: the destination's own first, then each routed source's.
  Each is receipted as any copy call is. One refused again receipts only its own tickets
  `store-refused`, with that call's refusal.
- When they all land on one source, or the placement cannot be read, the call's tickets are
  receipted `store-refused` and it is not sent again in that publish.
- The next `publish` resends exactly the `store-refused` tickets, so each team's tickets are
  filed as soon as its own tracker takes them and nothing is filed twice.

This holds for every copy call of the new tickets, the bound tickets and the withdrawals, each
call of a batch sent in several for the content-write caps included: a refused call, whichever
it is, is handled so, and every call after it is still sent. A resent call is a governed copy
call like any other, so under the content-write caps it may wait for room in the window the
refused call's creates were counted in. `settle` keeps the batch open while a ticket is
`store-refused`, naming each.

### Recovering refused writes

A write the public boundary refuses at `publish` is receipted in the batch's journal under the
local record kind `boundary-refused`: a copy's or comment's `error` of that kind whose
`boundary` holds the `destination` it would land on, the `surface` where the policy stopped
(`text`, `paths`, `metadata`, `locators`, or `unplaceable` for a write the routes leave nowhere
to land) and the `terms` it found. The record stays under `.onefollowup/` and is never sent to
a board; nothing resends a refused write as it stands. It awaits a rewrite, and the batch is not
settled while one does:

1. `onefollowup prepare --batch <ID>` continues the open pass and lists every write awaiting a
   rewrite under the task's "Writes awaiting a rewrite": each `boundary-refused` write, and each
   unresolved write `publish` would resend that the boundary now refuses, with its destination,
   surface and terms.
2. The verifying agent rewrites each so it names none of its terms: a copy by editing its ticket
   as verification does and staging it again with `onefollowup ticket copy`; a comment by
   staging it again with `onefollowup ticket comment` on the same item for the same root cause,
   carrying the rewritten body.
3. `onefollowup check --batch <ID>` refuses each write still naming a term, and each awaiting a
   rewrite none is staged for, and passes once every one is rewritten.
4. `onefollowup publish --batch <ID>` sends each rewrite once — a copy with the digest the
   passing `check` recorded, a comment in place of the refused one, whose old body is never
   sent — beside every other unsent write of the pass, and `onefollowup settle --batch <ID>`
   then closes the batch.

A batch onefollowup 0.16.0 left stuck recovers the same way, with no `.onefollowup/` file edited
by hand: its copies receipted `store-refused` (the routed-parent refusal among them) are resent
by the next publish, each screened first; a comment it recorded as a per-item error carrying the
boundary's refusal ("… which is not verified private: it carries a term of a private repository
…") awaits a rewrite as a `boundary-refused` one does; and a write already on a board is not
written again.

### Results

Each verb's result is one typed document of the library (`onefollowup::api`), stated here
once by example; `tests/contract.rs` holds every example to the library's type, so the two
cannot drift. A field shown `null`-able in the type (`status`, `version`, `url`, `author`,
`item`, `hook`) is `null` when there is none. Every document carries
`schema_version` 1. The nodes that implement a verb may add optional fields; changing a
field declared here is a contract change agreed with the manager first. `kinds` and
`config show` print the documents the configuration section describes.

#### `check`

```json
{
  "schema_version": 1,
  "batch": "nightly-2026-11-01",
  "sound": false,
  "problems": [
    {
      "subject": "drafts:nightly-2026-11-01/drafts/20261101T102500Z-flaky-resize-test",
      "message": "the input has no disposition; give it exactly one"
    }
  ]
}
```

This batch is not sound, so `check` exits 1, and stderr ends:

```text
- drafts:nightly-2026-11-01/drafts/20261101T102500Z-flaky-resize-test: the input has no disposition; give it exactly one
batch `nightly-2026-11-01` is not sound: 1 problem stands; `onefollowup check --batch nightly-2026-11-01` must pass
```

#### `comments answer`

Without `--dry-run`; with it, exactly the `comments gather --dry-run` document. `launches`
names every launched batch in launch order with its command's `exit` (`-1` when a signal ended
it; `null`, with an `error`, when it could not start). When a batch's command did not exit 0
the verb still prints this document, exiting 1: `failed` lists each such batch in launch order
and `settled` is `null`, since nothing was settled.

```json
{
  "schema_version": 2,
  "snapshot": "feedback/.snapshots/20261101T120000Z",
  "launches": [
    {
      "batch": "nightly-2026-11-01",
      "feedback": "feedback/nightly-2026-11-01/20261101T120000Z.md",
      "exit": 0
    }
  ],
  "settled": {
    "schema_version": 2,
    "snapshot": "feedback/.snapshots/20261101T120000Z",
    "settled": [
      {
        "batch": "nightly-2026-11-01",
        "feedback": "feedback/nightly-2026-11-01/20261101T120000Z.md",
        "writes": 2,
        "pending": 0,
        "verified": 2
      }
    ],
    "unanswered": [],
    "watermark": "2026-11-01T12:00:00Z"
  },
  "unanswered": []
}
```

#### `comments check`

```json
{
  "schema_version": 1,
  "feedback": "feedback/nightly-2026-11-01/20261101T120000Z.md",
  "sound": true,
  "problems": []
}
```

#### `comments gather`

```json
{
  "schema_version": 2,
  "snapshot": "feedback/.snapshots/20261101T120000Z",
  "dry_run": false,
  "items": 3,
  "selected": {
    "nightly-2026-11-01": 2
  },
  "left": 2,
  "selection": {
    "nightly-2026-11-01": [
      {
        "item": "followups:item-42",
        "comment": "IC_kwDOA1001",
        "url": "https://github.com/example/widgets/issues/42#issuecomment-1001"
      },
      {
        "item": "followups:item-43",
        "comment": "IC_kwDOA1002",
        "url": "https://github.com/example/widgets/issues/43#issuecomment-1002"
      }
    ]
  },
  "excluded": [
    {
      "item": "followups:item-42",
      "comment": "IC_kwDOA0999",
      "reason": "marked by batch nightly-2026-11-01"
    },
    {
      "item": "followups:item-44",
      "comment": "IC_kwDOA1003",
      "reason": "Owning runs field shortened and disagrees with the record"
    }
  ],
  "unanswered": [
    {
      "item": "followups:item-44",
      "comment": "IC_kwDOA1003",
      "url": "https://github.com/example/widgets/issues/44#issuecomment-1003",
      "last_changed": "2026-11-01T11:10:00Z",
      "reason": "Owning runs field shortened and disagrees with the record"
    }
  ],
  "takeovers": [
    "followups:item-43"
  ]
}
```

#### `comments launches`

```json
{
  "schema_version": 1,
  "snapshot": "feedback/.snapshots/20261101T120000Z",
  "launches": [
    {
      "batch": "nightly-2026-11-01",
      "feedback": "feedback/nightly-2026-11-01/20261101T120000Z.md"
    }
  ]
}
```

#### `comments settle`

```json
{
  "schema_version": 2,
  "snapshot": "feedback/.snapshots/20261101T120000Z",
  "settled": [
    {
      "batch": "nightly-2026-11-01",
      "feedback": "feedback/nightly-2026-11-01/20261101T120000Z.md",
      "writes": 2,
      "pending": 0,
      "verified": 1,
      "outstanding": 1
    }
  ],
  "unanswered": [
    {
      "item": "followups:item-43",
      "comment": "IC_kwDOA1002",
      "url": "https://github.com/example/widgets/issues/43#issuecomment-1002",
      "last_changed": "2026-11-01T11:05:00.250Z",
      "reason": "no reply IC_kwDOA2002 answering comment IC_kwDOA1002 under batch `nightly-2026-11-01`'s marker is on followups:item-43: the comment is answered again by the next unscoped pass"
    }
  ],
  "taken_over": [
    "followups:item-43"
  ],
  "pending": 1,
  "needs_attention": true,
  "watermark": "2026-11-01T11:05:00Z"
}
```

#### `draft`

```json
{
  "schema_version": 1,
  "batch": "nightly-2026-11-01",
  "draft": "drafts:nightly-2026-11-01/drafts/20261101T101500Z-layout-save-loses-resize",
  "path": ".follow-ups/tasks/nightly-2026-11-01/drafts/20261101T101500Z-layout-save-loses-resize.md"
}
```

#### `groom check`

```json
{
  "batch": "groom-20261121T090000000Z",
  "problems": [
    {
      "ticket": "followups:item-7",
      "rule": "low-confidence-close",
      "detail": "groom-20261121T090000000Z-1 line 2: a `fixed` verdict closes the ticket, which `low` confidence never does: raise the evidence to `medium` or `high`, or answer `keep` or `unresolved`"
    }
  ],
  "plan": {
    "fixed": [],
    "obsolete": [],
    "duplicates": [
      {
        "ticket": "followups:item-9",
        "status": "backlog",
        "verdict": "keep",
        "confidence": "high",
        "evidence": "src/layout.rs reads the size once since the fix",
        "deciding_commit": null,
        "evidence_paths": [
          "src/layout.rs"
        ],
        "repository": "github.com/example/widgets",
        "commit": "89abcdef0123456789abcdef0123456789abcdef",
        "duplicate_of": "followups:item-3",
        "root_cause": "the layout's save reads the window size twice",
        "left_for_person": null
      }
    ],
    "survivors": [
      {
        "ticket": "followups:item-3",
        "members": [
          "followups:item-3",
          "followups:item-9"
        ],
        "chosen_by": "claimed"
      }
    ],
    "kept": [
      {
        "ticket": "followups:item-3",
        "status": "in-progress",
        "verdict": "fixed",
        "confidence": "high",
        "evidence": "src/layout.rs reads the size once since the fix",
        "deciding_commit": "0123456789abcdef0123456789abcdef01234567",
        "evidence_paths": [
          "src/layout.rs"
        ],
        "repository": "github.com/example/widgets",
        "commit": "89abcdef0123456789abcdef0123456789abcdef",
        "duplicate_of": null,
        "root_cause": null,
        "left_for_person": "it is claimed (Queued, In Progress or In Review), which grooming never closes"
      }
    ],
    "unresolved": []
  }
}
```

#### `groom publish`

```json
{
  "batch": "groom-20261121T090000000Z",
  "confirmed": 3,
  "mismatched": [
    {
      "ticket": "followups:item-9",
      "expected": "status category `cancelled`",
      "found": "status category `backlog` (Backlog)"
    }
  ],
  "report": "/work/.onefollowup/groom/groom-20261121T090000000Z/report.md",
  "report_json": "/work/.onefollowup/groom/groom-20261121T090000000Z/report.json",
  "store_operations": [
    {
      "op": "read",
      "source": "followups",
      "destination": true,
      "items": 2
    },
    {
      "op": "update-many",
      "source": "followups",
      "destination": true,
      "items": 4
    },
    {
      "op": "comment-add-many",
      "source": "followups",
      "destination": true,
      "items": 3
    },
    {
      "op": "read",
      "source": "followups",
      "destination": true,
      "items": 4
    }
  ]
}
```

#### `groom prepare`

```json
{
  "schema_version": 3,
  "batch": "groom-20261121T090000000Z",
  "destination": "followups",
  "selected": 2,
  "unchanged": 48,
  "protected": 1,
  "sources": [
    {
      "source": "followups",
      "open": 49,
      "not_filed": 0,
      "selected": 2
    },
    {
      "source": "accepted",
      "open": 4,
      "not_filed": 3,
      "selected": 0
    }
  ],
  "shards": [
    {
      "shard": "groom-20261121T090000000Z-1",
      "task": "/work/.onefollowup/groom/groom-20261121T090000000Z/groom-20261121T090000000Z-1/task.md",
      "verdicts": "/work/.onefollowup/groom/groom-20261121T090000000Z/groom-20261121T090000000Z-1/verdicts.jsonl",
      "tickets": 2
    }
  ],
  "store_operations": [
    {
      "op": "list",
      "source": "followups",
      "destination": true,
      "items": 49
    },
    {
      "op": "list",
      "source": "accepted",
      "destination": true,
      "items": 4
    },
    {
      "op": "comments-since",
      "source": "followups",
      "destination": true,
      "items": 3
    },
    {
      "op": "comments-since",
      "source": "accepted",
      "destination": true,
      "items": 0
    },
    {
      "op": "read",
      "source": "followups",
      "destination": true,
      "items": 2
    }
  ]
}
```

#### `prepare`

```json
{
  "schema_version": 1,
  "batch": "nightly-2026-11-01",
  "drafts": 3,
  "inputs": 1,
  "answers": "dispositions/nightly-2026-11-01.json",
  "task_template": "tasks/nightly-2026-11-01/task.md",
  "duplicate_searches": [
    {
      "input": "drafts:nightly-2026-11-01/drafts/20261101T101500Z-layout-save-loses-resize",
      "stoplisted": [
        "after"
      ],
      "queries": [
        {
          "text": "layout save loses its size after a resize",
          "kind": "title",
          "hits": 0,
          "retained": 0,
          "capped": false
        },
        {
          "text": "layout",
          "kind": "term",
          "hits": 31,
          "retained": 21,
          "capped": true
        },
        {
          "text": "resize",
          "kind": "term",
          "hits": 2,
          "retained": 2,
          "capped": false
        },
        {
          "text": "layout.rs",
          "kind": "file",
          "hits": 1,
          "retained": 1,
          "capped": false
        }
      ],
      "matching": 1,
      "candidates": [
        {
          "item": "followups:item-17",
          "title": "widgets: a resize must keep the saved layout",
          "status": {
            "category": "done",
            "name": "Done"
          },
          "url": null,
          "root_cause": "resize-keeps-layout",
          "shared": [
            "resize",
            "layout.rs"
          ],
          "capped": [
            "layout"
          ]
        }
      ]
    }
  ]
}
```

#### `publish`

```json
{
  "schema_version": 1,
  "batch": "nightly-2026-11-01",
  "receipts": "receipts/nightly-2026-11-01.jsonl",
  "outcomes": [
    {
      "index": 0,
      "op": "copy",
      "item": "followups:item-42",
      "outcome": "created"
    }
  ],
  "quota_reads": 3,
  "governor": {
    "waits": [
      {
        "source": "followups",
        "resource": "graphql",
        "seconds": 60,
        "reason": "reserve"
      }
    ]
  }
}
```

`resumed`, present when it is not 0, counts the outcomes after the outbox's: an earlier
publish's writes this one sent again.

#### `settle`

A publish is marked settled only once every write of it is confirmed by its answer, found by
the read-back, skipped as unchanged, or refused for its own item (`invalid`, `protected`,
`route-command-failed` and the like, each recorded in `pending.json`). A batch that settles
exits 0 with the document below. One that does not exits 1 with the same document, `hook`
`null`, `retired` empty, `needs_attention` `true` and `unresolved` listing each write it could
not close out — `{"write", "op", "item", "standing", "error"}`, `write` naming it by where the
batch state records it (`publishes[0].writes[3]: the comment on followups:item-7`) and
`standing` one of `unsent`, `unconfirmed`, `store-refused` or `awaiting-rewrite`, the last
carrying `lands_on`, `surface` and `terms` where its record names them — and the pass stays open
for the next `publish`, or, for a write awaiting a rewrite, for the rewrite path (Recovering
refused writes, above). One whose latest answer to an input does not settle exits 1 before
anything else, closing nothing, with `read_back` and `confirmed` 0, `needs_attention` `true` and
`unsettled` naming each such input by qualified id; `unsettled` is omitted when empty.

```json
{
  "schema_version": 1,
  "batch": "nightly-2026-11-01",
  "read_back": 1,
  "confirmed": 1,
  "hook": {
    "argv": [
      "notify",
      "--batch-settled"
    ],
    "exit": 0
  },
  "retired": [
    "outbox/nightly-2026-11-01.json"
  ]
}
```

#### `snapshot`

```json
{
  "schema_version": 1,
  "batch": "nightly-2026-11-01",
  "drafts": 3,
  "inputs": 1,
  "empty": false,
  "store_operations": [
    {
      "op": "find",
      "source": "drafts",
      "destination": false,
      "items": 3,
      "searches": 1
    }
  ]
}
```

#### `statuses`

```json
{
  "schema_version": 1,
  "destination": "followups",
  "roles": [
    {
      "role": "proposal",
      "category": "backlog",
      "destination_names": [
        "Proposal"
      ]
    }
  ]
}
```

#### `ticket board-status`

```json
{
  "schema_version": 1,
  "batch": "nightly-2026-11-01",
  "item": "followups:item-42",
  "title": "widgets: a layout save reads one window size",
  "status": {
    "category": "backlog",
    "name": "Proposal"
  },
  "priority": "high",
  "version": "2026-11-01T11:59:58Z",
  "url": "https://github.com/example/widgets/issues/42",
  "comments": [
    {
      "id": "IC_kwDOA1001",
      "author": "alice",
      "url": "https://github.com/example/widgets/issues/42#issuecomment-1001",
      "last_changed": "2026-11-01T11:00:00Z",
      "body": "Seen again after a resize."
    }
  ]
}
```

#### `ticket comment`

```json
{
  "schema_version": 1,
  "batch": "nightly-2026-11-01",
  "index": 1,
  "write": {
    "op": "comment",
    "item": "followups:item-13",
    "root_cause": "export-dialog-drops-unicode",
    "body": "Additional evidence from follow-up run `nightly-2026-11-01`.\n\nSeen again.\n\n<!-- orchestrator:follow-up-comment run=\"nightly-2026-11-01\" root_cause=\"export-dialog-drops-unicode\" -->\n"
  }
}
```

#### `ticket copy`

```json
{
  "schema_version": 1,
  "batch": "nightly-2026-11-01",
  "index": 0,
  "write": {
    "op": "copy",
    "ticket": "drafts:nightly-2026-11-01/tickets/layout-save-reads-size-twice",
    "destination": "followups"
  }
}
```

#### `ticket re-estimate`

```json
{
  "schema_version": 1,
  "batch": "nightly-2026-11-01",
  "index": 2,
  "write": {
    "op": "re-estimate",
    "item": "followups:item-13",
    "priority_estimate": "high"
  }
}
```

#### `ticket relate`

```json
{
  "schema_version": 1,
  "batch": "nightly-2026-11-01",
  "index": 3,
  "write": {
    "op": "relate",
    "relation": "of-error",
    "from": "drafts:nightly-2026-11-01/tickets/client-acme-e1042",
    "to": "followups:item-7"
  }
}
```

#### `ticket search`

```json
{
  "schema_version": 1,
  "batch": "nightly-2026-11-01",
  "ticket": "layout-save-reads-size-twice",
  "query": "layout save window size",
  "hits": [
    {
      "item": "followups:item-42",
      "title": "widgets: a layout save reads one window size",
      "status": {
        "category": "backlog",
        "name": "Proposal"
      },
      "url": "https://github.com/example/widgets/issues/42"
    }
  ]
}
```

#### `ticket validate`

```json
{
  "schema_version": 1,
  "batch": "nightly-2026-11-01",
  "ticket": "layout-save-reads-size-twice",
  "sound": false,
  "problems": [
    "the ticket records the field `client`, which `fields` does not declare"
  ]
}
```
.

### As a library

Each command is one function in `onefollowup::api`, taking the resolved settings and the
command's own arguments and returning the typed result the command prints:

```rust,no_run
use onefollowup::api::{self, ConfigShowArgs};
use onefollowup::config::{self, Inputs};

let settings = config::resolve(&Inputs::from_process()?)?;
let shown = api::config_show(&settings, ConfigShowArgs { sources: true })?;
println!("{}", shown.config.destination);
# Ok::<(), onefollowup::Error>(())
```

Settings can also be given directly: `Settings::new(config)` holds a `Config` to the same
rules a file is held to.

### GitHub usage records

Every request a verb sends to a GitHub Projects destination is recorded by onetaskgraph into
the local usage store onevcs reads (`ONEVCS_USAGE_DIR`, else `$ONEVCS_HOME/usage`, else
`~/.onevcs/usage`; `ONEVCS_USAGE_DISABLE=1` records nothing). Each record carries
`onefollowup.verb`, the verb as the command line spells it (`prepare`, `comments answer`), and,
for a verb over one batch, `onefollowup.run`, the batch id; beside onetaskgraph's
`onetaskgraph.source` and `onetaskgraph.verb` and the labels inherited through
`ONEVCS_USAGE_LABELS`. A verb another verb runs, as `comments answer` gathers, is recorded
under the verb that was run. Recording sends no request and never fails a verb.

## Configuration

Every setting is resolved from, first to last, the first layer that states it winning:

1. **A flag.** `--set <KEY=VALUE>` sets any key (a dotted path for a nested one:
   `--set estimate.raise_at=5`); the most used keys have flags of their own —
   `--destination`, `--drafts-source`, `--store` — which beat `--set` for their key.
2. **An environment variable**, `ONEFOLLOWUP_<KEY>`, a nested key's segments joined by
   `__`: `ONEFOLLOWUP_ESTIMATE__RAISE_AT=5`.
3. **The file** `onefollowup.yaml`, found by `--config <PATH>`, else `ONEFOLLOWUP_CONFIG`,
   else the working directory.
4. **The default**, shipped in the binary
   ([`crates/onefollowup/defaults/onefollowup.yaml`](crates/onefollowup/defaults/onefollowup.yaml)).

A flag's or variable's value is YAML, so `5` is a number, `[a, b]` a list and
`{same: [x]}` a mapping. Mappings merge key by key across layers; a list or a scalar is
replaced whole. An unknown key, a wrongly typed value or a broken rule is refused, naming
the key and the layer that stated it. `config show --sources` names, for each top-level
key, the layer its value came from.

| Key | Default | Meaning |
|---|---|---|
| `store` | the store's own discovery | The onetaskgraph configuration: an `onetaskgraph.yaml`, or the directory holding one. |
| `drafts_source` | `drafts` | The source drafts are recorded in; declare it `visibility: private` in the store to record drafts about private repositories (Private drafts, below). |
| `destination` | `followups` | The source every ticket is copied to unless its kind names another; the store's own routes on that source still apply. |
| `ticket_sources` | `[]` | Further sources follow-up tickets live on — a board a person moves accepted tickets to — which grooming and the comment pass list beside the destinations and the boards their routes reach (Listed boards, under Grooming below). Each must be a source the store declares, or the configuration is refused naming this key and its layer. |
| `namespace` | `orchestrator` | Prefix of the comment markers (`orchestrator:follow-up-comment`) and the record's metadata key (`orchestrator.follow-up`). |
| `host_label` | the machine's hostname | The host a ticket records as having verified it. |
| `batch_id_pattern` | word characters, `.`, `@`, `+`, `-`, not dots alone | A batch id, matched in full. |
| `statuses` | proposal → `backlog`, accepted → `todo`, deferred → `draft`, queued → `queued`, in-progress → `in-progress`, in-review → `in-review`, done → `done`, cancelled → `cancelled` | Each status role mapped to a store status category, with `description`, `protected` (no batch withdraws an item at this role), `selected` (an agent picking up accepted work selects it) and `answered` (people's comments on an item at this role are answered by its batch; proposal and deferred by default). `in-review` holds an item taken up and waiting on a reviewer: a person, or the tooling that stopped the work for review, moves it there, onefollowup never does, and it is protected and claimed in grooming. |
| `rubric` | four severity levels, critical → low | Severity `levels` (each with the priority it estimates at and its meaning for users, development and resources), `areas`, `guidance`, `impact_lines`, `no_workaround`, `impact_parts`, `workaround_costs`. |
| `estimate` | `raise_at: 3`, `raise_cap: high`, `line_label: Priority estimate`, `line_template: builtin:estimate-line.j2` | An estimate is raised one level, capped at `raise_cap`, when a root cause fires consistently or has `raise_at` or more occurrences. `line_template` renders the estimate line and `line_label` is the label it is found by (The priority's inputs, below). |
| `task_template` | `builtin:task-template.md.j2` | The verifying agent's task template; a path, or `builtin:` for a shipped file. |
| `persona` | `builtin:persona.yaml` | The verifying agent's persona. |
| `comment_templates` | `evidence: builtin:comment-evidence.md.j2`, `reply: builtin:comment-reply.md.j2` | The visible part of an evidence comment and of a reply, each a path or `builtin:`; onefollowup appends the marker line after it (Templates, below). The default evidence comment, handed its sources, opens with one collapsed block summarised `Additional evidence from follow-up run <batch>.` holding `- Host:`, `- Basis: <origin> at <commit>`, `- Draft: <id>; <source>; transcript: <command>` and `- Witness:` bullets, then the evidence, any `Bears on the ticket:` paragraph and any question; without sources it opens with 0.5.0's line. The default reply is 0.5.0's, byte for byte. |
| `fields` | `{}` | Declared fields (below). |
| `kinds` | one kind, `root-cause` | Ticket kinds (below). |
| `default_kind` | `root-cause` | The kind a record without one is read as. |
| `relations` | `[]` | Relations between kinds (below). |
| `dispositions` | `filed`, `not-reproducible`, `already-fixed`, `too-low-impact` | The disposition catalogue (below): each entry's `name`, `description`, `requires` and `settles` (default `true`; every shipped entry settles). |
| `default_dispositions` | none | The dispositions every kind allows unless it lists its own; none allows the whole catalogue. |
| `routes` | `[]` | Ordered routes (below). |
| `hooks` | none | Commands run at named moments, and the `owner` a context file names (below). |
| `snapshot` | `launchable_for: 24h` | How long a dry run's comment snapshot stays launchable. |
| `groom` | `shard_size: 50`, `comment_overlap_seconds: 3600`, `max_age_days: 30`, `clones: .onefollowup/groom/clones`, `task_template: builtin:groom-task.md.j2`, `persona: builtin:groom-persona.yaml`, `comment_template: builtin:groom-comment.md.j2`, `plan_template: builtin:groom-plan.md.j2`, no `select_command` | The grooming pass (Grooming, below): how many tickets one shard's task holds (at least 1); how far before a record's `verified_at` a comment is still read as possibly unseen, well past GitHub's roughly 30-second search-index lag; how many days a record stays current (at least 1); where each repository's blob-less clone is kept, a relative path read against the store's directory; the shard task's template and its persona; the visible part of every comment `groom publish` posts, before the marker line onefollowup appends; and the template a passing `groom check` renders `plan.md` from; each template a path or `builtin:`. `select_command` is the selection hook, an argv `groom prepare` runs once per board group (Incremental selection, under Grooming below); an empty one is refused. `expire_after_days`, absent by default, is how many days (at least 1; 0 is refused) a filed ticket may go with no evidence before grooming expires it (Expiry, under Grooming below). `reopen_ungroomed`, `false` by default, lets grooming reopen a closed ticket the hook names that grooming did not close (Reopening, under Grooming below). |
| `comments` | none | `launch_command`: the argv `comments answer` runs once per launched batch, in onefollowup's working directory and environment, with `{"schema_version": 1, "batch", "feedback", "snapshot"}` on its stdin and, wherever an argument holds one, `{batch}` replaced with the batch, `{feedback}` with the path of the feedback file `comments launches` rendered for it, and `{snapshot}` with the snapshot directory. Its stdout and stderr are not printed; its exit code decides whether the pass settles. Without it `comments answer` is refused. |
| `governor` | `enabled: true`, `floor_percent: 20`, `reserve_factor: 1`, `peak_window_seconds: 300`, `burn_history_seconds: 86400`, `min_peak_per_minute: {graphql: 40, core: 60}`, `sample_seconds: 30`, `max_content_writes_per_hour: 250`, `max_content_writes_per_minute: 40`, `state_dir: $XDG_STATE_HOME/onefollowup/governor` (else `~/.local/state/onefollowup/governor`) | How every destination call is paced against the quota its destination reports (The quota governor, below): the floor as a percentage of each window's limit, the factor on the reserve kept for others, the span others' peak burn is measured over and how long it is remembered, the least rate in points a minute others are ever assumed to spend each resource at (a resource not named, 0), the longest a reading is used before it is taken again, the most content-creating writes every onefollowup process on the host sends one backend kind in any rolling hour and minute (counts, at least 1: no backend reports GitHub's secondary content-creation limit; half its stated 500 and 80, leaving room for a second machine), and the absolute host-level directory every onefollowup process shares the governor's state in (`null` when neither `XDG_STATE_HOME` nor `HOME` names an absolute directory: the state is then the process's alone). `enabled: false` sends every call at once. |

No key says *when* the loop runs; that is the host's schedule.

### Triage as configuration

Triage is declared, not programmed: kinds, the relations between them, dispositions,
ordered routes and command hooks, with today's strategy as the default. There is no rules
engine and no lifecycle policy.

**`fields`** — `{<name>: {description: <text>}}`, every field a ticket may record beyond
the record's own keys (`error_signature`, `client`, …). The verifying agent is shown each
description; any kind may record any declared field; a ticket recording an undeclared
field is refused by `ticket validate` and `check`. Values live in the ticket record (the
store's metadata slot) and in the ticket's visible section; a kind's `projections` can render
any of them into the record's `projected`, which a destination's `metadata_fields` can show on
a board field. A field declares no format.

**`kinds`** — a list, and `default_kind` names one. The verifying agent picks one kind per
ticket.

```yaml
- name: client-error
  description: One client's error.          # shown to the verifying agent
  ticket_template: templates/client.md.j2   # optional; default the shipped template
  render_template: templates/client-body.md.j2  # optional; default the authored body
  checks: [headings, title, {command: [lint-ticket]}]  # optional; default 0.5.0's (Checks, below)
  projections:                              # optional; default none
    client: "{{ fields.client }}"
  evidence_section: Evidence                # the default
  duplicates: {same: [error_code, client]}  # or `agent` (the default)
  priority: {model: estimate}               # or {fixed: high}
  initial_status: proposal                  # the status role a new ticket is copied in
  destination: errors                       # optional; default the top-level destination
  dispositions: [filed, wont-fix]           # optional; default `default_dispositions`
  fix_check: {command: [check-fixed]}       # optional; default none (Grooming, below)
```

`ticket_template` is the shape the verifying agent writes and `ticket validate` holds a ticket
to. `render_template` (a path, or `builtin:`) is what the destination body is rendered from at
`ticket copy` and `publish`, given every datum (Templates, below); omitted, the body is the
authored one with its estimate line, as 0.5.0 wrote it. The shipped `root-cause` kind names
`builtin:ticket-render.md.j2`. `projections` maps a name to a template
string, each rendered with the same data and written as `record.projected.<name>`, so any datum
— a section's text, or one part of it — reaches a board field through the destination's own
`metadata_fields` at path `[projected, <name>]`, with no field written by the agent; omitted, no
`projected` is written, and an authored record supplying it is refused. `evidence_section`
(default `Evidence`) is the section a `same` duplicate's merge stages as its evidence comment's
evidence, with the ticket's record as its sources. A `render_template` or comment template that
names no file and no shipped template, a projection that is not a string or whose name is not
one word, and an empty `evidence_section` are refused by key when the configuration loads.

`duplicates` says how a ticket of the kind is found to be one already filed. `agent` is the
agent searching the destination and judging whether an open ticket states the same thing;
its evidence then goes to that ticket by its id. `{same: [...]}` is exact matching on
declared fields, for kinds whose values are already exact: two tickets are one when every
listed field is equal after trimming whitespace and case-folding, and a ticket with any
listed field empty never merges. `priority: {model: estimate}` is the severity × frequency
estimate over `rubric` and `estimate`; `{fixed: <priority>}` gives every ticket that
priority.

`fix_check: {command: [argv]}`, absent by default, is the host's own check of whether a ticket of
the kind is fixed on its repository's default branch. The command alone decides it, and how: run
counts, pass rates, repeated test suites or any other kind of check live inside it, and
onefollowup counts no runs, knows no pass rate and adds up nothing. `groom prepare` runs it once
per selected ticket of the kind (A kind's fix check, under Grooming below); an empty argv is
refused.

**Duplicate candidates.** A duplicate worded differently shares no sentence with the ticket it
repeats, only a few distinctive words and the failing file, and a destination's text search
matches a query's words exactly. So under a kind whose duplicates the agent judges, `prepare`
searches each input for them itself, inside one batched search per source: its title, then one query
per distinctive term — up to 5 words of its title, then of its body's opening paragraph,
longest first, never a word of the shipped stoplist
([`duplicate-stoplist.txt`](crates/onefollowup/defaults/duplicate-stoplist.txt): common English
and words frequent on a follow-up board), the repository's own name, a word with a digit or a
path — and one per file name it names, up to 2, its paths' first. Every follow-up ticket another
batch filed that those queries found, at any status, open or closed, is a **candidate**, ranked by
how many of the uncapped queries found it, then the capped, then by how few items those queries
answered; a query answering more than 20 items is capped: it keeps only 21 of them, so its
reads and candidates stay bounded however crowded the destination, and what only it found ranks
last. The 21 is handed to the store as each query's limit, so the store stops reading a query
once it holds 21 matches — the first 21 a walk of every page would list, in that order — and
its `hits` count what the store answered, at most 21: a query answering 21 is still capped.
Each input is searched only in the source a ticket about it would be filed in: from each
destination its kinds name, the source onetaskgraph's routes place it in by its repository and
its classification (`sources route`), read from configuration alone, so a draft about a private
repository whose ticket a route sends to a private board is searched there, and never on the
public one. The
first 8 are rendered into the task under their draft or input and printed as
`duplicate_searches`; these numbers are onefollowup's constants, not settings. The find answers
every hit whole, so the kept-hit read reads again, with its comments, only what an answer can
relate — each input's rendered candidates and whatever a search other than a duplicate query
found; every other hit stays in the batch state as the find answered it, and the candidates
`check` recomputes from those reads are the ones `prepare` rendered. `check` refuses
an answer whose disposition requires a ticket while a rendered candidate of its input is neither
**related** — this batch's evidence comment staged or published on it, under a root cause the
answer names — nor **dismissed** in the answer's `dismissed` (`[{"item", "reason"}]`) with a
reason; an earlier pass's carried answers stand as they are, and an addition to one is held
as a new answer. A second ticket of one root cause
filed by the same batch, or one a concurrent batch files after this batch searched, is never a
candidate: only what the destination held when `prepare` searched is.

**Progress.** `prepare` writes one line on stderr as each phase starts and as it ends: the
snapshot read (`onefollowup prepare: snapshot read: started at <T>: batch <ID>`), the duplicate
find on each source searched with its drafts and searches (`duplicate find on <source>: started
at <T>: <N> drafts (<ids>), <M> searches`), the read of the kept hits with its items, and, under
relations, the relation reads with their tickets — each ending `finished: <R> requests, <P>
points, started at <T>, took <S> s`. Two finds running side by side print their lines as they
come, each naming its source. `publish` does the same for each destination call it makes: each
copy (`onefollowup publish: copy: started at <T>: <N> new tickets to <destination>`, or bound
tickets, or withdrawals), the ownership read of the existing items it writes (`<N> items to write
on <source>`), each `update-many` (`<N> updates on <source>`), each `comment add-many` (`<N>
comments on <source>`) and, under relations, the edge writes. `<T>` is when the phase began, to
the millisecond in UTC, and `<S>` how long it took, so a run's own log says where its time went.
While a phase runs it writes one line every 20 store requests it sent, `<R> requests, <P> points
so far, started at <T>, <S> s in`: the requests it sent a destination's backend — a source's write to its own files is
none — and the points each request's own response reported it cost (GitHub's `rateLimit {
cost }`), or, where none reported one, the source's own estimate — never a window's fall,
which other work on a shared token moves too, so a rate-limit read counts none. A phase that
does not run prints nothing. The lines are for people, not
a format: stdout and every record are the same with stderr discarded.

**The shipped ticket shape.** The verifying agent writes every part plain
([`ticket-template.md.j2`](crates/onefollowup/defaults/ticket-template.md.j2)): `## Root cause`;
`## Impact`'s labelled parts, the impact values in the record's `impact` alone;
`## The quota governor

Every destination call onefollowup makes, in every verb, is paced by a governor, so a pass
never spends a token it shares with others below their share, and never waits while quota is
ample. It reads what the destination reports through onetaskgraph (`GET /rate_limit` on a
GitHub source, and every response's `x-ratelimit-*` headers); a destination that reports
nothing — local-md, a stdio peer without `quota` — is never held.

- **Where.** At the store, once per destination call before it is sent, and once per backend
  request inside it through onetaskgraph's request gate, so one batched call is paced request
  by request. A call is admitted against its own next request — at what a request of its kind
  has been admitted at — never a whole earlier call's spend, which no window might leave room
  for. It only ever waits, never refuses: a batch it paces completes, however long it takes. No
  verb knows it is there.
- **The line.** For each resource (`graphql`, `core`, …), against the window of it that
  answered last, a request estimated to cost `c` goes at once while
  `remaining - own spend no reading has shown - c >= floor + reserve`. Own spend no reading
  has shown is every onefollowup process's requests in flight and any answered with no reading
  of that resource. The floor is `floor_percent` of the window's limit; the reserve is others'
  peak burn rate × the seconds until that window resets × `reserve_factor`, so it shrinks to
  nothing as the reset nears and a pass may then spend down to the floor. A request's cost is
  the destination's hint when it gives one, else the mean cost its responses reported of a read
  or a write on that resource (1 before any).
- **Windows.** One token can be answered from two windows of one resource, each with its own
  reset and its own remaining, interleaved request by request; `GET /rate_limit` reports
  whichever answers it. Every reading, fall and hold is kept to the window that answered
  (resource and reset): admission is against the live window that answered last, and no
  reading of one window decides a hold on another. A remaining that rises inside one window
  before its reset is ignored.
- **Own spend.** What each request's response said that very request cost — GitHub's
  `rateLimit { cost }`, which onetaskgraph reads on every GraphQL read it sends — else what it
  was admitted at. A REST read, `GET /rate_limit` among them, spends no GraphQL points. Each
  phase's progress lines count the same: the points of a request are its reported cost, else
  its hint.
- **Others' burn.** The fall in remaining between two readings of one window, less the cost
  reported by the response carrying the later one and less own spend no reading showed in
  between, over the interval, kept window by window: each interval belongs to the window (by
  its reset) both readings named, so a fall is never taken between readings of two windows,
  and a window's spend ends at its reset. The peak is each window's own, the most of any
  window remembered; two windows answering one token in turn are never added together into it,
  since each keeps its own reserve. The mean, which the hold line prints and nothing admits by,
  is everything others spent of every window remembered over the time those windows' readings
  span together, so one short window's burst is never printed as their rate. (0.14.1 and earlier added them, so a token other work
  spent at 14.3 points a minute read as a 104.9-a-minute peak and held a full window for most
  of an hour.) The reserve uses the peak in any one
  window over any `peak_window_seconds` within the last `burn_history_seconds`, never less than
  `min_peak_per_minute` — 40 GraphQL and 60 core points a minute, just above the 5-minute peaks
  measured on the shared token (35.6 and 57.1) — so a fresh process is protected before it has
  measured anything, and a quiet hour cannot shrink the reserve to nothing.
- **Waiting.** A held request prints one line on standard error naming the destination, the
  resource, the remaining, the floor and reserve, the request's own estimated cost and the
  window (by its reset) that held it, others' mean and peak burn and the expected resume, then
  re-reads every 30 seconds — that read itself passing the gate — and goes as soon as a reading
  admits it, or the window resets. A hold still held at a re-read past the resume time it
  announced prints the line again, with the same prefix and fields from that re-read — a fresh
  expected resume among them — and `; still held after <seconds>s` at its end, then again
  every 5 minutes while it lasts, so a held step is never silent past its own estimate. A hold
  admitted by its announced resume prints only its first line. The expected resume assumes
  remaining stays put while the reserve shrinks, so it is late by however much others spend
  meanwhile: others spending at the reserve's own rate keep a request held until the reset.
  A hold on the content-write caps prints a line each time it waits out to its resume and
  holds again.
- **What it guarantees.** Each request is admitted only against the latest reading of the
  window that answered last, less onefollowup's own spend no reading has shown. One process has at most one metered request in flight to
  each backend kind, even where a destination sends several at once: the next waits for its
  response's reading, or for its store call to end when the response carried none. So boards of
  different kinds, which draw on different allowances, are searched and read side by side, and
  boards of one kind, which share one token, take turns. Every process on the host admits
  against the one host state, which counts every process's cost in flight. So onefollowup's own
  spend can take a window under the floor by at most one request's estimate error per process. When others' spend
  takes remaining under the floor plus the reserve, nothing more is sent until a reading
  admits it. **It does not hold the floor against others**: another machine or consumer of
  the token can cross the floor by its own spend, which no reading shows until after.
- **Content-creating writes.** A request onetaskgraph's gate is told creates content (an
  issue, a comment), in a destination call, goes only while the host's content-creating writes
  to that backend kind in the last minute and the last hour, across every onefollowup process,
  leave room under `max_content_writes_per_minute` and `max_content_writes_per_hour` for every
  item it may carry, and those items are counted as it goes; otherwise it waits — one line on
  standard error — until the oldest counted writes leave the window. It is never refused. The
  caps count items, not requests: a source may batch several comments into one request
  (GitHub's `comment add-many` does), and the gate is told only that a request creates
  content, so a comment batch or a copy sends at most the lesser cap's items in one call, in
  order, and each call's first content-creating request is admitted only with room for all of
  them and counts all of them. A comment call refused after an earlier one of the same batch
  wrote answers each of its items as failed with that refusal. A refused copy call of a batch
  sent in several, whichever it is, is isolated to the landing source that refused it (Refused
  landing sources, above) or answers each of its tickets as failed with that refusal, and
  every call after it is still sent.
- **One state per host.** What the governor learns of a backend kind — its windows, the own
  spend no reading has shown and the cost still in flight, others' burn history, reported
  costs and the content-write window — is one state in `state_dir`, one file per backend kind
  (`<kind>.json`, written by nothing but the governor, under a lock beside it), so every
  destination of one kind and every onefollowup process on the host, whatever its work
  directory, share it, and a fresh process starts from the burn estimate others learned.
  Others' burn older than one `peak_window_seconds` is folded into one interval per window per
  fifth of it, so the state holds at most one interval per window a bucket of
  `burn_history_seconds` answered from, however many
  requests earlier windows made, and a request's bookkeeping costs the same on a host that has
  run for a day as on a fresh one. A
  missing, unreadable or other-schema state is no history, never a refusal; the cost in flight
  of a process that is gone is dropped. *Known limit:* two GitHub accounts used from one host
  share one window, each held to caps and a burn estimate that count the other's spend.
- **Reported.** Each verb's result carries `quota_reads` — the readings taken, which no
  `store_operations` entry counts — and `governor`, `{"waits": [{"source", "resource",
  "seconds", "reason"}]}`, `reason` `floor`, `reserve`, `content-per-minute` or
  `content-per-hour`; both are absent when the verb reached no destination.

## Examples`; `## Suggested fix`; the optional `## Rejected fixes` and `## Related tickets`;
and `## Evidence`, last, prose about what happened and nothing the record holds. The shipped
render ([`ticket-render.md.j2`](crates/onefollowup/defaults/ticket-render.md.j2)) ends
`## Impact` with a collapsed `Cost of the workaround` block, its first bullet the `- Workaround:`
line, then a collapsed `Priority calculation` block holding the `- Severity:`, `- Severity with
the workaround:` and estimate lines, all written from `impact`; and opens `## Suggested fix`'s
locations as a collapsed `Contributing locations` block. A fix with one unit is that block then
the unit, whose opening sentence or two says why the change removes the root cause; with two or
more units an overview saying how they fit together comes first. Each block is written as
ai-orchestrator 8bf72a30's `collapsed()` writes it.

**Checks** — `kinds[].checks`, the shape checks `ticket validate`, `ticket copy`, `check` and
`comments check` hold a ticket of the kind to, in order. Each is a built-in, `{check: <name>,
...parameters}` (or its bare name, every parameter at its default), or `{command: [argv...]}`.
Omitted, a kind keeps 0.5.0's: `headings`, `title`, and `impact` for an estimated kind. The
shipped `root-cause` kind names `[headings, title, impact, fix-units, evidence-prose,
witnesses]`. An unknown check, a parameter a check does not take or one of the wrong type is
refused by key when the configuration loads.

| Check | Parameters (default) | Refuses a ticket |
|---|---|---|
| `headings` | none | whose level-2 headings are not the `ticket_template`'s, in its order — a section whose guidance opens `<optional` may be left out — or one of which is empty. |
| `title` | `prefix` (`repository-name`, or `null` for none), `limit` (`120`) | whose title does not open with `<repository name>: `, the last part of the record's `repository`, or is longer than `limit` characters. |
| `impact` | `section` (`Impact`) | whose named section does not carry the rubric's `impact_parts` as `**<part>.**`, in order. The values are `impact`'s, held below whatever the checks. |
| `fix-units` | `section` (`Suggested fix`), `locations` (`Contributing locations`) | whose named section carries no `### <unit> — `<repository>`` subsection, or no non-empty `**<locations>.**` part of one `- <repository> `<path>`: <what it does>` bullet per location before the first unit; with exactly one unit, anything but that part before it; with two or more, no overview paragraph opening the section. Each refusal names the form that applies. |
| `evidence-prose` | `section` (`Evidence`) | whose named section carries a `Host:` or `Basis:` line, a qualified draft id, a 40-character commit or a transcript command — what the record holds. |
| `witnesses` | `required` (`true`) | whose record carries no witness (each is always held to `basis`). |
| `{command: [argv...]}` | — | for which the command, run in the verb's working directory and environment with the ticket on stdin as one JSON document (`schema_version: 1`, `authored_body`, `rendered_body` — `null` when the ticket does not render — `record` and `kind`), exits non-zero or prints anything: each line it printed is a refusal. Exit 0 and no output accepts it. |

**The priority's inputs.** Under every configuration, whatever the templates and `checks`, an
estimated kind's ticket records its impact values in its record's `impact`, one per
`rubric.impact_lines` label: `ticket validate`, `ticket copy` and `check` refuse one with no
`impact`, missing a label, carrying a label the rubric does not declare, or giving a severity —
the first and last labels — that is not a rubric level (and hold the two severities and the
workaround to the rubric's rules). For a ticket this release writes, the estimate at `publish`,
`ticket re-estimate`, the comment pass's settle, the relations rollup and a route's `severity`
read those values from `impact` alone, so a template may show them anywhere, in any syntax, or
nowhere. A record without `impact` — every ticket 0.5.0 wrote — is read by one fixed legacy read:
each label's `- <label>: <value>` line (or Linear's `* `) wherever it sits outside fenced code, a
collapsed block's content included. A bound `ticket copy` or a re-estimate of such a ticket
writes what the read found into `impact`; an unbound ticket must carry `impact` itself. A
legacy body whose lines cannot be read (a label missing or repeated) is estimated from its
`## Impact` as 0.5.0 estimated it and keeps no `impact`.

The estimate line is `estimate.line_template` rendered with `label`, `level`, `mitigated` (the
severity with the workaround), `frequency` (`consistent`, `intermittent` or `null`),
`occurrences`, `raise` (how it was raised, or why not) and `held` (the level its related
tickets' highest holds it at, or `null`): one line that, after an optional `- ` or `* `
bullet, opens with `<line_label>:`, or the estimate is refused. `publish`, `ticket
re-estimate`, the comment pass's settle and the relations rollup find that line by its label
anywhere in a body, outside fenced code and inside a collapsed block alike, and replace it in
place, keeping a `* ` bullet; a body carrying none has only its record and priority updated.
With no `render_template`, `publish` places a line an authored body lacks where 0.5.0 placed
it, after its `## Impact`'s severity with the workaround.

**`relations`** — named, typed edges between kinds, pointing from the more specific ticket
to the more general:

```yaml
- name: of-error
  from: client-error
  to: error
  cardinality: many-to-one         # or many-to-many
  decided_by: {match: [error_code]} # or `agent`
  store: parent                    # the store's parent relation, or `link` (a typed link)
  rollup: occurrences              # or `max`, or `none` (the default)
```

`decided_by: {match}` is deterministic and allowed only between two kinds that both find
duplicates by `same`, its fields exactly the `to` kind's `same` fields and all among the
`from` kind's: the related ticket is the `to` ticket — staged in the batch, or an open item of
its destination — whose values of those fields equal the `from` ticket's, compared as `same`
compares (trimmed, case-folded, an empty value matching nothing). Such an edge is **derived,
never asserted**: `ticket relate` and `check` refuse one staged by hand. No stub is generated:
`prepare` and `ticket validate` report each derived edge whose target does not exist as
`absent_targets` (`{"ticket", "relation", "kind", "fields"}`), the agent writes and stages that
ticket under its kind's template, and `check` refuses a staged `from` ticket whose target
neither exists nor is staged, naming the kind and fields. `agent` is the verifying agent
asserting edges as judgment, each with `ticket relate`.

Every proposed ticket and edge is held to this schema, at `ticket relate` and again at `check`:
a known kind and relation; ends of the relation's `from` and `to` kinds; at most one edge of a
`many-to-one` relation from one `from` ticket, counting the edges the store already holds; and
a `store: parent` edge joining two tickets of one source (a `link` may cross sources). An
edge's identity is its relation and its two ends, so a retry writes nothing for an edge that
exists and receipts it `exists`. `publish` copies a ticket after each new ticket its edges
point to, so its record's `edges` (`[{"relation", "to"}]`) names that ticket's item, then
writes the batch's edges in one `task parent set-many` and one `task link add-many` — a link's
`type` being the relation's name — receipting each. `prepare` reads the edges the tickets it
found already hold in one `task relations`; an item a staged edge names is read too, and
`check` asks for another `prepare` when an edge's item end was found after it. A link
`task relations` reports with `other_end: missing` — one end lost it, as a whole-body rewrite
of a local-md item does — is reported as `missing_links` (`{"item", "relation", "other"}`) and
restored when the batch states that edge again. A configuration with no relations makes none
of these calls.

`rollup` feeds the `to` ticket's priority estimate over its direct edges, staged ones counted:
`occurrences` adds each related ticket's occurrence count to the count the estimate raises on;
`max` keeps the estimate no lower than the highest of its related tickets' own estimates. A
related ticket's own estimate takes nothing of its own related tickets, so a rollup is one
hop. The result is written as any re-estimate is, guarded by the priority onefollowup last
wrote, so a person's priority stands; an existing item the batch's edges reach is re-estimated
in the batch's `update-many`. Closing a ticket closes no related ticket. Refused: `store:
parent` with `many-to-many`; `match` with `many-to-many`; a `rollup` into a kind of fixed
priority.

New evidence goes on the most specific ticket observed: `ticket comment` given the declared
fields observed (`--field`) resolves, of the `same` kinds whose listed fields they fill, the
existing ticket of the most specific — a kind being more specific than the `to` of a
match-decided relation from it — and refuses a comment naming a less specific ticket while
the more specific one exists.

**`dispositions`** — the catalogue every input is given exactly one of, carrying what its
`requires` names:

```yaml
- name: filed
  description: Filed as a new ticket or as evidence on an existing one.
  requires: [ticket]   # any of: ticket, change, reason
  settles: true        # optional; default true
```

`requires: [ticket]` is the only statement that an input is filed; `reason` and `change`
file nothing. An entry with `settles: false` leaves its input open until its root cause is
ready: it may not require `ticket`, since it files nothing, and such an entry is refused when
the configuration loads, naming the key. An input answered with it is checked as any answer
is, against what its `requires` names, but is never written to
`dispositions/<batch>.carried.json`; the next pass of the batch asks for it again, as an input
with no carried answer, and may give it any answer. `settle` of a batch whose latest answer to
any input does not settle closes nothing: it names each such input under `unsettled` and exits
1, so the batch stays open for another pass. The verifying agent's task says which
dispositions do not settle. An answer to an input carried from an earlier pass is an
**addition** when it names the carried disposition, that disposition requires `ticket`, its
`kind` is the carried `kind`, and its `root_causes` hold every carried root cause plus at least
one more: `check` accepts it, `publish` files the new root causes as it files any, and the
carried entry becomes the addition. Every other answer to a carried input, one changing its
kind among them, is refused as the input carrying 2 dispositions, so a settled answer is never
replaced and never loses a root cause. `default_dispositions` (a nonempty catalogue subset) is what every kind
allows unless it lists its own `dispositions`; with neither, a kind allows the whole
catalogue. The verifying agent assigns every input a kind, including one it does not file,
and an input's kind need not equal the kind of a ticket it names.

**`routes`** — an ordered list matched deterministically against each ticket; the first
match wins:

```yaml
- name: on-call
  match:                       # every key optional
    kind: [client-error]
    severity: [critical]       # the rubric severity the ticket records
    repository: ["github.com/example/*"]
    path: ["src/**"]
    relations: {of-error: {min: 2}}   # edges at either end, staged ones counted
  set:                         # every key optional; applied over the kind's defaults
    status_role: accepted
    priority: urgent
    labels: [incident]
    assignee: alice            # one person, as the destination names people
  command: [rotation, today]   # optional escape hatch
```

`command` runs before the ticket's write with
`{"schema_version": 1, "ticket": <record>, "kind", "severity", "repository", "paths", "route"}`
on stdin; its stdout is empty or a JSON object of `status_role`, `priority`, `labels` and
`assignee` overriding `set`, and a non-zero exit withholds that ticket's write, receipted
as `route-command-failed`. `relations` counts a relation's edges at either end of the ticket,
staged ones included. An existing item the batch re-estimates is matched too: its route's
`command` runs before that item's write with the same document, its stdout's `priority` and
`assignee` overriding the route's `set`, and a non-zero exit withholds that item's writes alone
(its re-estimate, assignee and evidence comment), receipted `route-command-failed`. A route's
`labels`, like its `status_role`, are written only when its ticket is copied: an existing item
keeps its labels unchanged, since onetaskgraph's batched update has no additive label update on
an existing item (its `TaskUpdate` deliberately carries no labels). So an existing root cause a
later batch's third edge makes `widespread-root-cause` takes the route's `high` priority, and
not its `widespread` label.

A ticket has **one assignee**, as a Linear issue does, written only to a source whose store
configuration sets `config.assignees: true` — the destination, and the drafts source the copy
carries it from; `check` refuses a route assigning on a kind where either does not, naming the
route, the source and the setting. A new ticket's assignee lands with the copy that creates it;
an existing ticket's is written in the batch's `update-many`, held with `when_assignees` to
exactly the person its record's `board_assignee` names (none: unassigned), so it lands only
while the item holds exactly what onefollowup last wrote. A write that lands records the person
in `board_assignee`; one the guard holds keeps the person's assignment — a second assignee a
person added included — and is receipted `assignee-held`. The assignee travels in calls the
batch already sends; a configuration that assigns nobody writes no assignee and records no
`board_assignee`.

**`hooks`** — a map from the moment a hook fires to its argv, and the `owner` a context
file names. Two moments exist; any other key is refused:

- `batch_preparing`: `prepare` and `snapshot` run it before they snapshot (a pass `snapshot`
  opened, or one with a publish still unresolved, is continued by either without running it
  again, its newly recorded drafts added; one after a settled pass, which `snapshot` does not
  save, runs it), with `{"schema_version": 1, "batch": "<id>"}` on stdin. Its stdout is the additional inputs
  needing a disposition, `{"schema_version": 1, "inputs": [{"id", "source", "summary",
  "detail"}]}`, `source` saying where the input came from (such as `budget-overrun`). A
  non-zero exit or any other stdout fails `prepare` or `snapshot`, naming the hook, with nothing
  snapshotted.
- `batch_settled`: `settle` runs it with the settled batch's summary on stdin,
  `{"schema_version": 1, "batch", "writes", "read_back", "confirmed", "pending",
  "needs_attention", "receipts"}`.

A hook runs in the verb's working directory and environment, its argv exactly as configured —
unless an argument holds the placeholder **`{context_file}`**. Then onefollowup writes a
JSON **context file** for that one call, replaces the placeholder with the file's path
wherever it appears, and removes the file once the hook exits; stdin is unchanged. The file is
an instance of an engine's human-item phase context — onepipeline 0.110.2's `PhaseContext`
(its `schemas/human-items.schema.json`), read by `onepipeline human-items raise --phase <P>
--context <FILE>`, which refuses any member it does not know — and
[`crates/onefollowup/schemas/hook-context.schema.json`](crates/onefollowup/schemas/hook-context.schema.json)
declares it:

- `owner`: `{"session", "run", "plan"}`, that release's `HumanItemOwner`, from `hooks.owner`
  (`run` and `plan` `null` when not given);
- `dedup_key`: `<namespace>.follow-up/<batch>/<hook>`, the same every time the batch runs the
  hook, so settling a batch again names the same item;
- `tickets`: one `{"id", "url", "priority"}` — that release's `Ticket`, in the store's
  priority vocabulary — per ticket the batch's receipts say it created or updated, in the order
  the journal first names each, read in one store read: `url` is the URL the destination states,
  else a `file://` URL of the file a source keeps it in, else its id;
- `vars`: the hook's stdin document but for its `schema_version`, each member as text (a
  string as itself, any other scalar as its JSON spelling, a list or mapping as compact JSON),
  which an engine's title and body templates expand as `{{ batch }}`.

**`hooks.owner`** — `{session, run, plan}`, `session` required and the others optional; each
value is a literal, or one whole `${NAME}` read from the verb's environment when it runs. A hook
naming `{context_file}` without `hooks.owner` is refused when the configuration loads; a
variable that is unset or empty refuses the verb before it changes anything, naming the
variable (exit 2). A hook naming no placeholder is handed exactly what it was before, and no
file is written.

A worked example: the configuration below has an engine raise its `follow-up-review` phase —
a `ticket_review` hook of its `human_items` configuration — after every settle:

```yaml
host_label: build-host-1
hooks:
  batch_settled: [onepipeline, human-items, raise, --phase, follow-up-review, --context, '{context_file}']
  owner:
    session: follow-ups@build-host-1
    run: ${FOLLOW_UP_RUN}
```

A worked example: the context file a settle of a batch that updated one ticket and created
another hands it, its store at `/srv/follow-ups`:

```json
{
  "owner": {
    "session": "follow-ups@build-host-1",
    "run": "run-2026-11-08",
    "plan": null
  },
  "dedup_key": "orchestrator.follow-up/nightly-2026-11-08/batch_settled",
  "tickets": [
    {
      "id": "followups:widgets-the-theme-resets-after-an-update",
      "url": "https://tracker.example/widgets/issues/7",
      "priority": "medium"
    },
    {
      "id": "followups:widgets-a-resize-flickers-the-toolbar",
      "url": "file:///srv/follow-ups/followups-root/tasks/widgets-a-resize-flickers-the-toolbar.md",
      "priority": "medium"
    }
  ],
  "vars": {
    "batch": "nightly-2026-11-08",
    "writes": "2",
    "read_back": "0",
    "confirmed": "0",
    "pending": "0",
    "needs_attention": "false",
    "receipts": "/srv/follow-ups/.onefollowup/receipts/nightly-2026-11-08.jsonl"
  }
}
```

`crates/onefollowup-e2e/tests/e2e/hook_context.rs` runs this configuration and holds the file its
settle writes to this example.

### Templates

Every ticket-facing template — a kind's `ticket_template` and `render_template`, both
`comment_templates`, each of a kind's `projections`, and the task template's ticket example —
is a Jinja template (minijinja) given the same data:

| Variable | What it is |
|---|---|
| `rubric` | The configured rubric (`levels`, `areas`, `guidance`, `impact_lines`, `no_workaround`, `impact_parts`, `workaround_costs`). |
| `estimate` | The configured `estimate` (`raise_at`, `raise_cap`, `line_label`, `line_template`). |
| `fields` | For a ticket, each declared field it records mapped to its value; otherwise each declared field mapped to `{description}`. |
| `declared_fields` | Every declared field mapped to `{description}`, with or without a ticket. |
| `kind` | The ticket's kind as configured (`name`, `description`, …); for a comment, the kind of the ticket it is on. |
| `batch` | The batch rendering. |
| `destination` | The source the ticket is copied to, or the comment's item is on. |
| `namespace` | The configured `namespace`. |
| `ticket` | For a ticket: `title`, `slug`, `body` (authored, verbatim), `sections`, and `section(name)` (the section named, or none). Each section is `{name, content, lead, parts, lines, subsections}`: `content` its text trimmed, `lead` its text before the first `**Label.**` part, `- Label: value` line or `###` subsection, `parts` every `**Label.**` part of the section, those inside its subsections included, as `{label, text}` (the text, every paragraph of it, running to the next part, the next `###` subsection or the end of the section), `lines` every `- Label: value` line as `{label, value, text}` (`text` the whole line), and `subsections` every `###` subsection as `{heading, content}`. Fenced code is never read as any of these. |
| `record` | For a ticket: every key of its record as it will be stored — `projected` included once the projections are rendered, for the render template. |
| `estimate_line` | For a ticket: `{level, line, mitigated, frequency, occurrences, raise}` — the estimate's level, the estimate line `estimate.line_template` renders (`null` for a fixed-priority kind), the severity with the workaround, `consistent`/`intermittent` or `null`, the occurrences counted, and how the estimate was raised or why not. The authored `body` carries no estimate line; a render template places `estimate_line.line` itself. |
| `comment` | For a comment: `batch`, `root_cause`, `evidence`, `bears_on`, `question` (each `null` when not given) and `sources` (`host`, `basis`, `drafts`, `witnesses`, `draft_sources`, `transcripts`, or `null`); for a reply, `answers`, `verdict`, `url`, `author` and `response` instead of the evidence's parts. The reply shape a feedback file quotes is rendered once per verdict, its `response` the placeholder `<your reply, in your words>`. |

Every template may call **`collapsed(summary, content)`**, which writes one expandable block in
the authored form onetaskgraph's README states ("Expandable blocks"): `<details>` alone,
`<summary>…</summary>`, a blank line, the content, a blank line, `</details>`. The store writes
that form as each destination's own (Linear's `+++`). So a host's `render_template`, comment
templates and `projections` put any datum in the body, in a collapsed block, on a board field,
or nowhere, while the record keeps every value.

Only the renderer writes a block and only onefollowup writes a marker: under every
configuration, a ticket's authored title or body, and every part handed to `ticket comment`
(the evidence, the bears-on paragraph and the question), carrying a `<details>` or `</details>`
line outside fenced code, or a comment-marker line, is refused before anything is staged. A
comment's text is its template rendered, a blank line, then the marker as its last line; a
template never writes the marker. A comment's owner and kind are read from that marker alone,
so 0.5.0's comments (an opening line, the text, the marker), those opening with a collapsed
block, and those any configured template rendered are each counted as the occurrence of, and
owned by, the batch and root cause their marker names.

[`examples/replaced-shape`](examples/replaced-shape) replaces all four templates, and
`crates/onefollowup-e2e/tests/e2e/template_data.rs` prints every variable above through them.

## Examples

[`examples/`](examples) holds five worked configurations, each directory an
`onefollowup.yaml`, the `onetaskgraph.yaml` it relies on, and the templates and scripts it
names. `crates/onefollowup-e2e/tests/e2e/examples.rs` runs one batch of each through the built
binary, its sources replaced by local-md sources of the same names, to the outcome stated here.

**[`replaced-shape`](examples/replaced-shape)** — the default `root-cause` kind with its ticket
shape, destination body and both comments the host's own, in YAML and templates alone. Its
`render_template` shows the record's host, basis and witnesses in a `## Provenance` section,
collapses the workaround's cost and the contributing locations, and shows no estimate line; its
agents record the impact values in `impact` alone, and its `checks` leave `fix-units` out, its
fix one paragraph and its locations;
its evidence template puts the evidence first and lists its sources (host, basis, each draft with
its source and transcript, each witness) in the open; its reply puts the response first; its
`projections` render the root cause's text and the `Who is affected` part of `## Impact` into
`projected`, which its `onetaskgraph.yaml`'s `metadata_fields` show on board fields. Batch: one
draft filed as a ticket carrying a witness; a later batch's evidence comment on it, with its
sources, bears-on paragraph and question, and its re-estimate; a third batch's evidence and
re-estimate counting three occurrences, which move the item's priority from `medium` to `high`
with no estimate line in the body; the first batch's next pass counting those comments as
occurrences and re-copying the changed ticket, its projections updated. Where: `followups`.

**[`single-root-cause`](examples/single-root-cause)** — one root-cause kind and no relations:
the configuration an orchestrator repository uses to keep today's behaviour, every input given
the `root-cause` kind. Batch: two drafts name the root cause `stale-cache-lease`, a third names
one already on the board, and the `batch_preparing` hook
([`scripts/follow-up-budget-inputs.sh`](examples/single-root-cause/scripts/follow-up-budget-inputs.sh))
adds one over-budget change the agent cannot reproduce. Filed: one new `root-cause` ticket
naming both drafts, at Proposal, its priority estimated; one evidence comment on the existing
ticket; the input disposed `not-reproducible`. Linked: nothing. Where: every ticket on
`followups`, or wherever that source's own routes send it. The `batch_settled` hook raises the
batch's follow-up review through `onepipeline`, handing it the context file (`hooks`, above)
owned by the session `${FOLLOW_UP_SESSION}` names.

**[`symptoms-and-root-causes`](examples/symptoms-and-root-causes)** — a team on Linear:
symptom tickets, one sub-issue per client decided by match, and root causes linked to symptoms
many-to-many by the agent, with rollups. Batch: drafts report `TIMEOUT-42` for clients `acme`
and `globex`, and `PAY-7` for `acme`; the agent judges that the same stale cache lease causes
both. `prepare` tells the agent the two symptom targets are absent, and it writes and stages
them. Filed: the root cause `stale-cache-lease`, symptoms `TIMEOUT-42` and `PAY-7`, and
client-symptoms `TIMEOUT-42/acme`, `TIMEOUT-42/globex` and `PAY-7/acme`. Linked: each
client-symptom a sub-issue of its symptom (derived from the `same` field `error_signature`,
never asserted, while the root cause, whose duplicates the agent judges, is only ever linked by
the agent); each symptom `caused-by` the root cause, as two edges the agent asserted, each also
shown as a Linear `related` relation through the source's `link_types`. Rollups: each symptom
counts its client-symptoms' occurrences; the root cause's estimate is no lower than its highest
symptom's. A later draft for `TIMEOUT-42` and `acme` adds evidence to that client-symptom, the
most specific ticket observed (`ticket comment --field error_signature=TIMEOUT-42 --field
client=acme`). When a third symptom is linked, the root cause matches `widespread-root-cause`;
linked in a later batch, the existing root cause takes its `high` priority and keeps its labels
(a route's labels are written when its ticket is copied).
Where: everything on the Linear team `ENG`. A GitHub variant needs `sub_issues: parent` on a
board of its own, since a parent there is a sub-issue.

**[`typed-destinations`](examples/typed-destinations)** — bugs, improvements and security
findings on different destinations, critical bugs escalated by a notify command. Batch: a
critical bug, a high-severity bug, an improvement and a security finding; `check` would refuse
the security input disposed `too-low-impact`, which its kind does not allow. Filed: the critical
bug on `bug-tracker` at urgent, labelled `escalated`, after
[`scripts/notify-oncall.sh`](examples/typed-destinations/scripts/notify-oncall.sh) received it
on stdin, paged through the team's `oncall` CLI and printed `{"assignee": "<this week's on-call
display name>"}`, so it is assigned to that person; the high bug on `bug-tracker`, labelled
`bug`, at its estimate, assigned to the person `jane.doe` (a Linear display name); a later batch
that finds a person reassigned either ticket leaves that person's choice; the improvement on
`product-triage` at low; the security finding on `security-tracker`, merged with any open ticket
of the same `error_signature` (the bug and improvement duplicates being the agent's judgment).
If the notify command exits non-zero only that ticket's write is withheld, receipted
`route-command-failed`, and `settle` records it pending so a retry stays visible. Linked:
nothing. The assignee travels from the drafts source to `bug-tracker`, so both set
`config.assignees: true` — the drafts source too, or `check` refuses the routes that assign.

**[`inline-fixes`](examples/inline-fixes)** — small certain fixes land as `fixed-inline`,
allowed only for the kind this repository's own change can fix; everything else is proposed
under a fixed low priority. Batch: one `root-cause` draft fixed in the run's own change, one
other `root-cause` draft and one `external-defect` draft. `external-defect` lists no
`dispositions`, so it inherits `default_dispositions`, which omit `fixed-inline`. Filed: nothing
for the first, disposed `fixed-inline` naming its change (and `check` refuses that disposition
with no change named, and on an `external-defect` input); one ticket for each of the others on
`backlog`, at Proposal, priority low. Linked: nothing.

## The comment pass

People answer follow-up tickets on the destination — a question, a correction, a reason a
ticket is wrong — and each comment is answered once, by the batch that owns the ticket, with any
change it calls for made without overwriting what a person edited meanwhile. The pass is four
verbs, its destination work three store calls:

1. **`comments gather`** reads the board, never this host's checkout, for who owns each ticket.
   Per destination it makes one field-narrowed task listing of the items whose **Host** field —
   the board field projecting the record's `<namespace>.follow-up/host` (the record's own value
   where no field projects it) — names `host_label`, at a status whose role is `answered`; then
   one comments-since listing narrowed the same, from the destination's watermark (none: every
   comment; `--since`: the instant given). The owning batch is the last line of the item's
   **Owning runs** field (the record's last `owning_runs` entry where no field projects it); a
   field the projection shortened owns by the record's last entry only where the record's list
   begins with the lines the field shows, and is otherwise unanswered as "Owning runs field
   shortened and disagrees with the record". An empty field, or a last line `batch_id_pattern`
   does not admit, leaves the ticket's comments unanswered with that reason. The ticket's slug is
   the record's `root_cause`; no receipt, batch state or drafts-source copy is needed, so a
   ticket filed before this release, or from another clone, is answered alike. A ticket whose
   Host field names this host while its record names another is **reassigned here** — under
   takeover: its whole comment history is read by id in one batched detail read, so its older
   comments behind the watermark are answered too. A comment is left out only for one of three
   reasons: a reply of any batch answers it as it now stands (a reply answers the version its
   gathering quoted, so a comment edited after it is selected again); it carries any onefollowup
   marker; a bot wrote it. Every other comment is selected for its owning batch, or named in
   `unanswered` with its item, comment id, URL, last change and why — none is skipped silently.
   `--item` and `--batch` scope the pass to this host's items, reading every comment of them.
   Under a relation with a `rollup`, gathering also reads the selected items' relations in one
   `task relations` and their related tickets in one read; a configuration with no rollup makes
   neither call. The snapshot, `feedback/.snapshots/<stamp>/`, holds `snapshot.json` (what was
   selected, left out and why, what is unanswered, which items are under takeover),
   `gathering.json` (the listings, each takeover's history, what onefollowup last wrote to each
   selected item — its drafts-source copy, or the listed task where there is none — and the
   rollup reads) and `last-written/`, one readable file per selected item, labelled as what
   onefollowup last wrote and not the destination's current text.
2. **`comments launches`** claims the snapshot once (`launched.json`) and writes each selected
   batch's feedback file, `feedback/<batch>/<stamp>.md`: the task template rendered with `mode`
   `feedback` (the shipped one's `task-template/feedback.md.j2`), quoting each comment under its
   anchor with the reply opening and markers its reply carries. Where the batch holds no ticket
   file for a quoted issue — a batch a person added to its Owning runs field, a ticket filed
   before this release, or from another clone — launching writes one: the ticket a batch of this
   checkout authored for the item where it holds one, otherwise what onefollowup last wrote —
   the destination's rendering of the ticket — each carrying the record as the board's fields
   read it. A ticket that stood at the launch as that rendering is held by `comments check`
   only to what the agent's change adds, and settle writes its body as it stands, never
   rendering it again, against the same last-written baseline. The answering agent changes the
   quoted issues' tickets in the batch's tickets directory — `status: cancelled` withdraws one —
   posts one reply per comment through the store, and writes its account,
   `feedback/<batch>/<stamp>.responses.json`. Each batch's tickets are kept as they stood at the
   launch, under the snapshot's `tickets/`, so what the agent changed is known.
3. **`comments check`** holds the account to the snapshot: one response per quoted comment, in
   order, each on the issue it was quoted on and owned by the batch, with its reply's id; and
   the batch's tickets to changing only quoted issues' tickets, each still sound.
4. **`comments settle`** makes one batched read of every item a sound account quotes and every
   item `pending.json` names, with their comments, verifying each reply there. It then sends, in
   one `update-many`, every change: a changed ticket's title, content, record and repositories,
   the re-estimate its comments and confirming replies give (a rollup's related tickets
   included), guarded by the priority onefollowup last wrote, and a withdrawal's status while
   the item is at a status that is not `protected` — each item's write held to the version the
   read returned. A write is **withheld** into `pending.json` where the read shows the item
   differs from what onefollowup last wrote to it (its title, its content less the estimate
   line, or its record less what onefollowup's own writes move), so a person's edit — before
   the gathering or after it — stands. An entry `pending.json` already held is cleared once the
   read shows it landed, retried in the same `update-many` once the item again holds what
   onefollowup last wrote, and otherwise kept. A reply the read does not show is recorded there
   too. A settle with anything pending, an unsound account or an unanswered comment says
   `needs_attention`. Landed writes are kept in step in the drafts source.

   Every write is **held to the board** as one field-narrowed task listing per destination
   written reads it just before the `update-many`: only the host an item's Host field names
   writes it. A write to an item the listing does not list as this host's is withheld into
   `pending.json` as **reassigned away**. An item under takeover takes only the write that ends
   the takeover — sent once every person's comment on it is answered by a verified reply, and
   carrying the Host and Owning runs fields into the record (a record-only write where no
   answer changed the ticket); any other write to it is withheld as **awaiting the takeover**
   and sent by its own path once the takeover has ended. Every write carries a person's edit of
   the Host and Owning runs fields into the record — the Owning runs field line by line — so the
   projection writes back the text the field holds and never the record's old value; a
   shortened Owning runs field that disagrees with the record withholds the write. A takeover
   whose ticket the field index does not yet list is taken over by the next pass after it does.
   Every comment no verified reply answers — left out by the gathering for a reason other than
   the three exemptions, its batch's command failed or never started, its account unsound, or
   its reply not shown by the read — is named in `unanswered`.

**Across boards.** The pass reads every listed board (Listed boards, under Grooming below), each
with its own watermark, `feedback/.watermark-<board>.json`, and `--item` takes an item of any
listed board. On a board other than the top-level destination only tickets this host filed are
answered, as everywhere, by their Host field. When the listed boards form more than one board
group, `comments launches` writes one feedback file per batch and group,
`feedback/<batch>/<stamp>.<group>.md` (`<group>` `shared`, or `private-<board>`), and a view of
the snapshot per group, `groups/<group>/` under it, holding the same `snapshot.json`,
`gathering.json` and `last-written/` cut to that group's items — the tickets it edited and a
rollup's related tickets included — with each quoted ticket's file under
`groups/<group>/tickets/<batch>/`. `comments.launch_command` runs once per such file, its
`{feedback}` and `{snapshot}` naming that file and that view, so nothing its arguments, its stdin
or the files they name holds is another group's text. `comments check` and `comments settle`
still hold and write every ticket of the batch, each group's account and ticket changes read from
its own view. With one group, every path is as before.

**The watermark moves only in settle**, for an unscoped snapshot: to the earliest of the
listing's own watermark — the source's time set back by its consistency window — and the last
change of every unanswered comment the listing listed, rounded down to the whole second, since
a listing includes comments changed at its start instant. Without an unanswered comment it never
moves earlier than it stood; a `--since` listing that finds an older unanswered comment moves
it back to that comment. So every unanswered comment is listed again by the next pass, and one a
verified reply answers is left as answered. A takeover's history comments do not move it: a
ticket under takeover is read whole by every pass until its takeover ends. A pass scoped by
`--item` or `--batch` moves nothing.

**`comments answer`** is the pass in one verb, so a host keeps no state between its steps: it
gathers unscoped (from `--since` when given), launches that snapshot, runs
`comments.launch_command` as each batch's answering dispatch, and settles every batch that
exited 0, naming every comment of a failed batch unanswered. It exits 1 while any comment is
unanswered, and the next `comments answer` lists each again.

**`publish` is held to the board too, but for evidence comments.** An evidence comment goes to
the item it is staged on whichever host its Host field names, takeover or not, and is receipted
with the store's answer: several hosts run against one board, and a recurrence another host's
ticket already tracks is evidence its owner reads there. Every other write to an existing item
stays the owning host's. Before its first such write on a destination whose configuration
projects the record's `host` to a field (its `metadata_fields`), it reads the Host and Owning
runs fields of the existing items it writes there, by their ids in one batched read; it lists no
board. A publish whose only writes to existing items are evidence comments reads none, and a
destination that projects no Host field is not read and holds no write. A bound copy, withdrawal,
re-estimate or assignee to an item whose Host field does not name this host, or that is gone, is
receipted `reassigned-away`, one to an item whose fields could not be read `store-refused`, and one to an item under takeover `awaiting-takeover` — each
named withheld in `pending.json` and sent by the next `publish` once the board lets this host
write it — and each write carries a person's Owning runs edit into the record. An evidence
comment an earlier release withheld so is sent by the next `publish`, its entry dropped, and
one its receipt or the read-back of its marker confirms is never sent again. A closed item
takes an evidence comment as an open one does, and only an expired one is reopened by it
(Reopening on evidence, below). `settle` keeps a withheld write's publish open, its entry
pending, while its hook still runs.

**Reopening on evidence.** An evidence comment whose target prepare read *expired* — at the
`cancelled` role's status category, holding an expiry record (`<namespace>.expiry`, below) that
this reads, its `reopened_at` null, and no duplicate link — also moves the target to the
`proposal` role's status and sets that record's `reopened_at`, held to the version prepare read,
in the per-source `update-many` sent before the comments: in the target's re-estimate entry
where the batch re-estimates it, else an entry of its own, so a publish of only comments and
reopens sends one `update-many` per board and nothing more. It costs no read. **A reopen is
evidence**, as the comment is: the board's Host field never holds it, so it lands on another
host's ticket, a publish of only comments and reopens lists no hosts, and beside a withheld
re-estimate it goes alone. Whoever wrote the expiry record — grooming, or another tool closing
tickets for the same reason — the comment reopens the ticket. A ticket closed otherwise (fixed,
a duplicate, obsolete, by a person, or reopened already) stays closed; one whose expiry record
this does not read is never reopened, receipted `expiry-record-unreadable`. Each reopen is
receipted as a `reopen` line of the journal and printed as an outcome of op `reopen` at its
comment's index: `written`, `confirmed` (a resumed publish's read-back found it reopened, its
answer lost: nothing is written), or left as found — the target's version moved since prepare
read it (`version-moved`), never written over the change. An answered reopen is never sent again.
After the comments, one status read per board (no comments) of only the targets prepare read
open whose evidence record is older than now less `groom.expire_after_days` plus a day — overdue
ones included — and of any whose reopen found its version moved, finds each grooming expired
meanwhile, which one more `update-many` per board reopens, held to that read's version. With no
such target neither is sent; with the key unset, none is.

## Grooming

`groom prepare` and `groom check` keep a destination's open tickets true, current and unique:
prepare, then one verifying agent per shard, then check until it passes, then `groom publish`
sends the plan. **The agent only judges**, by filling a verdict record per ticket:
whether the ticket is fixed or obsolete on its repository's default branch, whether it shares one root cause with
another open ticket of its kind or is caused by one, whether a closed ticket grooming closed has
regressed, and what new evidence a kept ticket gains. Selection, checking that judgement's
evidence, clustering, survivors and protection are code, and where a kind declares a
`fix_check`, the host's own check — never an agent — decides whether its tickets are fixed.

**Listed boards.** One list names every board a follow-up ticket may live on, each once: the
top-level `destination` and each kind's `destination`, in configuration order, each followed by
the boards the store's `routes` on it send items to; then each `ticket_sources` source. Grooming
lists each with one listing and one `comments_since` read, and the comment pass lists each
(The comment pass, above). On every listed board but the top-level destination — a **shared
board**, which people also file on — grooming acts only on open tickets holding a
`<namespace>.follow-up` record; the rest are counted `not_filed` and never selected, sharded,
snapshotted, closed, folded or commented, and a ticket there at a status the store reads as
`unknown` is protected as claimed, left to people. With no routes and no `ticket_sources`, the
destination is the one board, with the same store calls as before.

**Board groups.** Each listed board declared `visibility: private` in the store is a group of
its own; every other listed board shares one group. Each shard holds one board's tickets, each
group has its own snapshot, and a shard's task names only its group's: no text of one group's
tickets reaches another group's task or snapshot. A duplicate across boards is refused
(`duplicate-across-boards`), whether the two boards share a group or not: the store closes a
duplicate only into a ticket of its own board. One between two tickets of one board is planned
as any other.

**The batch**, `.onefollowup/groom/<batch>/` (`<batch>` is `groom-<UTC stamp>`), holds
`batch.json` (what prepare listed, fetched and selected, each board with its group and snapshot,
each shard's board and snapshot, each ticket's protection, digest and overlap comments, and
`verified_at`), the snapshot of every open ticket's id, title, status, URL, repositories and
content, for duplicate detection — `snapshot.json`, or with more than one group one
`snapshot-<group>.json` per group — one `<batch>-<k>/task.md` per shard —
`groom.task_template` rendered with its tickets and their comments, each repository's clone path
and fetched default-branch commit, the snapshot's path, the verdict schema and the rules below — and the
`verdicts.jsonl` beside it the agent writes. A passing check writes `plan.json` and `plan.md`; publish writes
`receipts.json`, `report.md` and `report.json`, and retires every other file of the batch but
`plan.json` and `plan.md`. A repository
`host/owner/name` is cloned from `https://host/owner/name.git` and verified at its default
branch — the one its origin's `HEAD` names, read again on every fetch, so a repository whose
default branch changes is followed; git's own `url.<base>.insteadOf` points that elsewhere.

**Incremental selection.** A ticket is selected when it holds no `groom` record, or one of a
schema this does not read; its digest differs from the one recorded; its repository's default branch
moved since the recorded commit and the diff touches one of its `evidence_paths` (a path, or a
directory holding a changed path) — or moved at all when it has none, or no longer holds that
commit; its record is older than `groom.max_age_days`; `--full` is given; or a comment on it
that carries no grooming marker (a line `<!-- <namespace>:follow-up-comment … kind="groom" …
-->`, the line every comment `groom publish` posts ends in) is new activity against its own record:
created or edited later than its `verified_at`, or inside the overlap (later than `verified_at`
less `groom.comment_overlap_seconds`) with its id absent from the record's `overlap_comments` or
held there with a different last-edited time. An older comment is compared by time, so is never
new activity. A `protected` count is the selected tickets at a claimed status.

**Re-checking a cause.** For each configured relation, whatever its `rollup` (which says only
how priorities add up), an open ticket of its `to` kind is selected with the reason
`symptoms-closed` when every ticket related to it by that relation — its children under a
`parent` relation, each incoming link of the relation's name under a `link` one, each of the
relation's `from` kind — is closed, at least one exists, and at least one closed after its
`groom` record's `verified_at` (or it has no record). A symptom closed after that time is one
whose own `groom` record was verified at or after it (grooming read it open then, and it is
closed now), or whose source says it last changed after it; local-md says no such time, so
there only grooming's own records tell. Prepare learns this from one `task relations` read of
the open `to`-kind tickets and one batched read of their related tickets, made only when such a
relation is configured. Grooming never closes a cause for this reason: the verifying agent
judges it like any selected ticket, and once a pass has recorded it, the symptoms that pass
weighed select it no more. Its task names, by title and link, only the symptoms on boards of the
cause's own board group, and gives only the number of the rest.

**Expiry.** With `groom.expire_after_days` set (at least 1; absent by default, when nothing
expires), `groom prepare` plans the expiry of each listed open ticket holding the
`<namespace>.follow-up` record and a readable evidence record whose **latest evidence** is older
than now less that period. A ticket's latest evidence is the newest of its creation, its
follow-up record's `verified_at`, its expiry record's `reopened_at` (so a reopened ticket is not
expired again within the period even if its comment never landed — an open ticket whose record
names no reopen counts as reopened by this pass), and the last change of its newest onefollowup
evidence comment (a `follow-up-comment` marker naming a root cause, neither a reply nor
grooming's). The comment window is derived as before. A ticket the window covers — its readable
`groom` record's `verified_at` less `comment_overlap_seconds` at or after the window start — is
decided from its evidence record and the pass's comment listing, which holds every comment since
its record; any other holding a readable evidence record (its `groom` record older than
`max_age_days`, absent or unreadable) is selected anyway, so it is decided from its whole comment
list in the batched read, at no further request. A dry run, reading no comments, plans no such
ticket's expiry and names it in `expiry_unread` for the written pass. A ticket holding no
readable evidence record is never expired; the first `groom` record this release writes on it
carries one. An expiring ticket goes to no agent and is in no snapshot; one at the `accepted`
role's status or claimed is kept, its `left_for_person` saying why, and `groom check` plans the
rest `expired`. `groom publish` reads each in its status read, which decides its protection as a
close's, and closes it at the `cancelled` role's status in its board's `update-many`, writing a
fresh expiry record (`by` the batch, `reopened_at` null) in the same entry and posting no
comment; the close is held to the version prepare listed, so a change since — a comment among
it — leaves the ticket open, receipted. Prepare's result counts them in `expiring`, and a batch
is written when `shards` is non-empty or `expiring` is above 0, so `"shards": []` can name a
written batch. **The evidence record** grooming writes in the same `update-many` entry as each
`groom` record — with the key set every time, and with it unset only where the ticket already
holds one — computed from the whole comment list of prepare's batched read, so it costs no
request and is never older than the `groom` record beside it. **Keeping the record true:** a
written batch sets a missing `reopened_at` (to its `verified_at`) on each listed open ticket
whose expiry record names no reopen, only in an `update-many` it sends to that board anyway and
held to the listed version, so a person's later close is not taken for an expiry. *Residual:* a
person who reopens an expired ticket and closes it again before grooming next runs leaves its
record naming no reopen, so later evidence reopens it once more.

**Another writer's expiry.** Any tool that closes a follow-up ticket for having no recent
evidence may write the expiry record onto it — `{"schema_version": 1, "expired_at": RFC 3339,
"latest_evidence_at": RFC 3339, "by": "<its label>", "reopened_at": null}` at
`<namespace>.expiry` (`onefollowup::formats::expiry`) — and `publish` reopens it when evidence
lands, as it does one grooming expired. Older releases ignore it.

**The selection hook**, `groom.select_command`, an argv defaulting to none, lets a host add
tickets it knows a change affects. `groom prepare`, `--dry-run` included, runs it once per board
group of the listed boards (once for a host with no private board), after listing every board,
fetching each repository and applying the built-in selection, in onefollowup's working directory
and environment. A host's own command may read whatever it likes; running it per group is what
keeps a reason written from one group's ticket away from another group's agent.

- Its stdin is `{"schema_version": 1, "batch", "tickets": [{"id", "board", "title", "status",
  "kind", "repositories", "groom", "selected"}], "commits": {"<host/owner/name>": "<40-hex>"}}`,
  holding once each groomable open ticket of that group's boards. `board` is its source,
  `status` its `{"category", "name"}`, `kind` its follow-up record's kind (else `default_kind`),
  `groom` its groom record or `null`, and `selected` the built-in reasons that already select it
  (`[]` when none); `commits` holds the fetched default-branch commit of each repository those
  tickets name.
- Its stdout is `{"schema_version": 1, "selected": [{"ticket", "reason"}]}`, each reason one
  non-empty line. An invocation may name only groomable open tickets of its own group's boards,
  and closed tickets of those boards, each a **reopen candidate** (Reopening, below).
  Each ticket it names is selected, with `host: <reason>` added to its reasons, and that reason is
  shown only in the task of the shard holding that ticket, and in `plan.md`. It only adds: a
  ticket the built-in rules select stays selected whatever the hook says, and `--full` still
  selects every open ticket.
- Naming a ticket that is neither a groomable open ticket nor a closed ticket of the invocation's
  own group — one no board holds, one of another group, an open one a shared board holds without
  the follow-up record, or a closed one a shared board holds without it — a non-zero exit, or
  stdout that is not that document makes `groom prepare` exit 2, naming the command and the
  problem, with no batch written.

The batch records each selected ticket's reasons, and each shard's task shows them to the
verifying agent.

**Kinds.** The snapshot and each shard's task carry every ticket's kind: its follow-up record's
`kind`, else `default_kind`; the snapshot also carries its follow-up record's declared `fields`.
The task renders each kind's `description` and its `duplicates` rule. A duplicate joins two
tickets of one kind (`duplicate-cross-kind`), and under a kind whose `duplicates` is `{same:
[...]}` only two whose listed fields are each set and equal as `same` compares them, trimmed and
case-folded (`duplicate-fields-differ`). A ticket names the ticket that causes it, and the
relation, in `caused_by`, instead of being folded into it: the relation's `from` must be the
ticket's kind and its `to` the cause's (`cause-relation`); a relation `decided_by: {match}`,
whose edges the verify loop derives, is never asserted (`cause-derived`); a `store: parent`
relation joins two tickets of one board (`cause-across-sources`), and no edge joins two board
groups (`cause-across-groups`); a verdict names a cause or a duplicate, never both
(`cause-and-duplicate`); and under a `many-to-one` relation a ticket already holding an edge of
that relation to another ticket gains no second (`cause-already-set`). The same edge already held
is no problem: publish receipts it `exists` and writes nothing. Publish writes the edge, and
closes and folds neither ticket for it.

**A kind's fix check.** For each selected ticket of a kind declaring `fix_check` — reopen
candidates included — `groom prepare` runs its command once, after fetching each repository, in
onefollowup's working directory and environment, one ticket at a time and with no deadline of its
own, since a host may run a test suite many times inside it.

- Its stdin is `{"schema_version": 1, "batch", "ticket", "kind", "repository", "commit",
  "clone"}`: `repository` the first of the ticket's repositories prepare fetched, `commit` the
  default-branch commit prepare fetched of it, and `clone` its clone's path.
- Its stdout is `{"schema_version": 1, "outcome": "fixed" | "not_fixed" | "cannot_tell",
  "evidence": <non-empty text>}`. A non-zero exit or another document is recorded as
  `cannot_tell`, its evidence naming the failure, and the pass goes on. A ticket naming no
  repository prepare fetched is recorded `cannot_tell` without running it. A ticket the store
  holds no repository for is taken to name its follow-up record's `repository`, throughout grooming.
- Prepare records each answer as `{"schema_version": 1, "ticket", "repository", "commit",
  "outcome", "evidence", "checked_at"}`, one line of `groom/<batch>/fix-checks.jsonl`, the only
  place `groom check`, `plan.md` and `groom publish` read an outcome from. **It runs once per
  ticket per pass**: no verb runs it but prepare, no agent can ask for it, and nothing that
  retries part of a pass — a shard verified again, `check` run again, publish run again or
  resumed — runs it again or reads any other answer than the recorded one.
- `groom prepare --dry-run` runs no fix check: its result lists under `fix_checks` each ticket a
  real prepare would check (`{"ticket", "kind", "repository"}`), and records nothing. A real
  prepare lists the tickets it checked there too.

What the outcome decides, and what an agent is still asked:

- An open ticket answered `fixed`: onefollowup plans its close as `fixed` itself, its deciding
  commit the fetched commit, under every protection any close has — claimed, at the `accepted`
  role's status, or at a status no role maps on a shared board — each of which leaves it for a
  person instead (a fix check's answer alone never closes a Todo ticket). No agent is asked about
  it: it is in no shard's task and no snapshot.
- An open ticket answered `not_fixed` or `cannot_tell`: its shard's agent judges it, its task
  showing the outcome and evidence beside that ticket alone. The agent may keep it (with new
  evidence), fold it as a duplicate, or name its cause; `check` refuses a `fixed` or `regressed`
  for it (`fix-check-decides`) and, where the check answered `not_fixed`, an `obsolete` too
  (`fix-check-not-fixed`).
- A reopen candidate answered `not_fixed`: onefollowup plans its reopen itself, under every rule
  of Reopening below but the agent's verdict. Answered `fixed` or `cannot_tell`, it stays closed
  with nothing posted. No agent is asked about it.
- `cannot_tell` therefore changes nothing: an open ticket stays open unless an agent folds it or
  finds it obsolete, and a closed one stays closed.

A kind declaring no `fix_check` is groomed as before, with `regressed` as below. **A fix check's
evidence reaches no other ticket, board or agent**: it appears only in its own ticket's close or
reopen comment, its own entry in its shard's task, and its own entry in the local `plan.md`, and
in no snapshot or other ticket's comment or task entry.

**Reopening.** A closed ticket the selection hook names, of its own invocation's board group, is
read in prepare's batched read and becomes a reopen candidate in a shard of its own board (a kind
with a fix check: in none, its check deciding it). On a shared board it must hold the follow-up
record, as every ticket grooming acts on there does. With no selection hook, nothing is reopened.

- A candidate of a kind without a fix check is answered only `regressed` or `keep`, naming no
  duplicate, cause or new evidence (`reopen-not-candidate`, which also refuses `regressed` on an
  open ticket); on `keep` it stays closed with nothing posted. A `regressed` verdict needs `high`
  confidence (`reopen-below-bar`) and a deciding commit verified an ancestor of the fetched
  default branch (`commit-not-on-main`), and is refused on a candidate whose `groom` record does
  not show grooming closed it — a `fixed` or `obsolete` record (`reopen-not-groomed`) — unless
  `groom.reopen_ungroomed` is set.
- With `groom.reopen_ungroomed: true` (`false` by default), a candidate grooming did not close —
  a person did, or another tool — is reopened too, on the same `regressed` verdict or fix check's
  `not_fixed`. The selection hook then answers for overruling that close. What a person did before
  prepare read the ticket does not hold it back, as their close is what is being reopened; a
  comment of theirs, or any change of its status or `groom` record, between prepare's read and
  publish's leaves it for them (`reopen-person-acted`).
- A candidate a person has acted on since grooming closed it is left for a person, listed with
  the reason `reopen-person-acted`, its ticket unchanged and uncommented. Acting means a comment
  carrying no onefollowup marker and not written by a bot, made or edited after the record's
  `verified_at`, or a status other than the one that verdict closes to when prepare or publish
  reads it. A status changed and then put back does not count: the ticket stands where grooming
  left it by that person's own hand, the store keeps no status history to find it by, and
  reopening only puts it back at the `proposal` role's status for a person to decide.
- A person may act after prepare read the ticket, so publish looks again before it reopens (see
  Publish).

**What it costs in store calls.** Prepare reads the selected tickets' edges in one `task
relations` call, made only when a configured relation `decided_by: agent` joins two kinds of the
groomable open tickets; reopen candidates ride prepare's batched read (a `--dry-run` naming one
reads the candidates alone, without comments). Publish adds at most one `task parent set-many`
and one `task link add-many`. A configuration with no such relation and no reopen candidate makes
none of these, so neither grooming budget's figure moves.

**The comment watermark** is derived on every pass and never stored: the `comments_since` read
starts at the earliest `verified_at` among the open tickets holding a record, less the overlap,
floored at `now - groom.max_age_days - overlap`, since an older record selects its ticket anyway.
So a ticket whose record did not move holds the read's start back until it does, and no comment
activity on an open ticket is passed over unless a published record of that ticket was taken
after it. `verified_at` is when prepare's comment read began, never the publish time, so a
comment made or edited while the batch is verified, checked or published selects the ticket next
pass.

**The verdict record**, one JSON object per line of a shard's `verdicts.jsonl`, `schema_version`
2, every key required and no other read: `ticket` (an id prepare listed in the shard); `verdict`
(`keep`, `fixed`, `obsolete`, `unresolved` or `regressed`); `confidence` (`high`, `medium` or
`low`); `evidence` (non-empty text); `deciding_commit` (a 40-hex commit for `fixed`, `obsolete`
and `regressed`, else `null`); `evidence_paths` (repository-relative paths, possibly `[]`);
`duplicate_of` (a ticket id of the snapshot, or `null`); `root_cause` (one line, set exactly when
`duplicate_of` is); `seam_repository` (`host/owner/name`, or `null`); `caused_by` (`{"ticket": <a
ticket id of the shard's snapshot>, "relation": <a relation name>}`, or `null` — naming the
relation settles which edge is meant where more than one relation joins the two kinds); and
`new_evidence` (non-empty text, or `null`; only a `keep` may carry text). A schema-1 line is
refused (`schema-version`). An agent's line never carries a fix check's outcome or evidence: a
line with any other key, `outcome` or `evidence` of a fix check among them, is refused as
`unknown-key`.

**Check's rules**, each problem naming its `rule` and `ticket`:

| Rule | Refused when |
|---|---|
| `verdict-record` | A line is not one JSON object. |
| `schema-version` | Its `schema_version` is not 2. |
| `unknown-key` | It carries a key the record does not have. |
| `missing-field` | It leaves out a key (`null` is how a nullable one is left empty). |
| `invalid-value` | A value is outside its enum or shape: an unknown `verdict` or `confidence`, a `deciding_commit` that is not 40 hex, a path that leaves the repository, a `seam_repository` that is not `host/owner/name`. |
| `evidence-required` | Its `evidence` is empty. |
| `deciding-commit` | A `fixed`, `obsolete` or `regressed` verdict names no `deciding_commit`, or another verdict names one. |
| `root-cause-required` | It names `duplicate_of` and no `root_cause`. |
| `duplicate-of-self`, `duplicate-of-unknown` | `duplicate_of` names the ticket itself, or no groomable open ticket of the batch's snapshots. |
| `duplicate-across-boards` | `duplicate_of` — or a plan's fold — joins two tickets of different boards, in one board group or two, naming both: the store closes a duplicate only into a ticket of its own board, and nothing joins a private board's tickets to another board's. |
| `duplicate-cross-kind` | `duplicate_of` — or a plan's fold — joins tickets of two kinds. |
| `duplicate-fields-differ` | `duplicate_of` joins two tickets of a kind whose `duplicates` is `{same: [...]}`, and a listed field differs, or is empty on either, as `same` compares them. |
| `cause-relation` | `caused_by` names the ticket itself, a ticket that is no open ticket of the shard's snapshot, or a relation not configured or whose `from` and `to` are not the ticket's kind and the cause's. |
| `cause-derived` | `caused_by` names a relation `decided_by: {match}`, whose edges the verify loop derives. |
| `cause-across-sources` | `caused_by` names a `store: parent` relation, and the ticket and its cause are on two boards. |
| `cause-across-groups` | `caused_by` names a ticket of another board group. |
| `cause-and-duplicate` | It names both `caused_by` and `duplicate_of`. |
| `cause-already-set` | `caused_by` names a `many-to-one` relation, and the ticket already holds an edge of it to another ticket. |
| `new-evidence-keep-only` | It carries `new_evidence` and is not `keep`. |
| `fix-check-decides` | A ticket whose kind's fix check answered is given `fixed` or `regressed`, or a plan closes or reopens a ticket on a fix check whose recorded answer says otherwise. |
| `fix-check-not-fixed` | A ticket whose fix check answered `not_fixed` is given `obsolete`. |
| `reopen-not-candidate` | `regressed` is given an open ticket, a reopen candidate is given another verdict or names a duplicate, cause or new evidence, or a plan reopens a ticket that is not a candidate or that a person acted on. |
| `reopen-not-groomed` | `regressed` is given — or a plan reopens — a candidate whose `groom` record does not show grooming closed it, and `groom.reopen_ungroomed` is not set. |
| `reopen-below-bar` | A `regressed` verdict, or a plan's reopen, is short of `high` confidence. |
| `unknown-ticket` | It names a ticket its shard does not list. |
| `missing-verdict`, `duplicate-verdict` | A shard's ticket has no verdict record, or more than one. |
| `low-confidence-close` | A `fixed` or `obsolete` verdict is `low` confidence. |
| `commit-not-on-main` | A `fixed`, `obsolete` or `regressed` verdict's `deciding_commit` is not an ancestor, in its clone, of the default-branch commit prepare fetched for any of the ticket's repositories. |
| `claimed-closed`, `claimed-folded` | A plan closes, or folds as a duplicate, a ticket at the `queued`, `in-progress` or `in-review` role's status. |
| `todo-folded` | A plan folds a ticket at the `accepted` role's status (Todo). |
| `todo-close-below-bar` | A plan closes a Todo ticket short of definitely outdated: a `high`-confidence `fixed` or `obsolete` verdict whose `deciding_commit` is verified an ancestor of the fetched default branch. |
| `plan-record` | `plan.json` is not this batch's plan, or plans a ticket the batch did not list. |

**The plan.** A ticket at a non-claimable status (the proposal or deferred role's, or one no
role maps) may be closed or folded. A Queued, In Progress or In Review ticket is never closed or
folded, and a Todo ticket never folded and closed only when definitely outdated; any of them may
survive a cluster, and with a closing or duplicate verdict it is kept, `left_for_person` saying why, with
its verdict and evidence. Duplicate links are unioned into clusters, which members closing as
`fixed` or `obsolete` leave. Each cluster's survivor is, in order: claimed (Queued, In
Progress or In Review), then Todo, then a member in the repository most members name as `seam_repository`,
then the most evidence (the most evidence paths, then the longest evidence), then the oldest;
any survivor the agent implies is ignored. A member this batch did not select is ranked by
what `snapshot.json` holds of it, its repositories and creation time, and is never folded. Everything not closed or folded is `kept`, and an `unresolved` one is also listed under
`unresolved`. **A plan is input**: the `plan.json` a batch holds when check runs is what publish
sends, so check holds it to the protection rules beside the plan it computes, and refuses one
that breaks them without writing over it; once it is removed or corrected, check passes and
writes its computed plan. Beyond the agents' verdicts, the plan holds each close a fix check
decided (`fix_check: true` on its entry), each reopen under `reopened` (an agent's `regressed`, or a
candidate's fix check answering `not_fixed`), each edge to a cause under `edges` (`ticket`,
`cause`, `relation`, `store`), and on each kept entry whose `keep` carried new evidence the
ticket does not already hold, that `new_evidence`. A candidate kept closed is listed in `kept`
with `candidate: true`, and publish writes it nothing.

**`plan.md`.** A passing `groom check` writes `plan.md` beside `plan.json`, rendered from the plan
it computed with `groom.plan_template` (`builtin:groom-plan.md.j2` by default; a path or
`builtin:` like every template), for a person — or a host's own approval step — to read before
publishing. It opens with a count of each action (close, fold into a survivor, left for a person,
unresolved, kept, selected, reopen, cause link, new evidence), then lists, action by action and
each ticket with its board: each close (verdict, confidence, deciding commit, evidence), each
fold with its survivor, each reopen, each cause link, each new-evidence comment, each ticket left
for a person and why, each unresolved one, and each selected ticket's reasons, every ticket by
title and link; and in each ticket's own entry, its fix check's outcome, evidence and commit, and
whether the check decided its close or reopen. The template is given `plan`: `batch`,
`destination`, `counts` (`close`, `fold`, `left_for_person`, `unresolved`, `kept`, `selected`,
`reopen`, `link`, `new_evidence`, `expire`), the lists `closes`, `folds`, `left_for_person`,
`unresolved`, `reopens`, `new_evidence` and `expires` (each ticket expired for no recent evidence,
listed in `plan.md` only where there is one) — each entry's `ticket`, `title`, `url`, `board`, `verdict`,
`confidence`, `evidence`, `evidence_paths`, `deciding_commit`, `repository`, `commit`,
`root_cause`, `reason` (why it is left), `survivor` (`ticket`, `title`, `url`, `board`),
`reasons`, `kind`, `new_evidence`, `decided_by_fix_check` and `fix_check` (its own check's
`outcome`, `evidence`, `repository` and `commit`, or null) — `links` (each edge's `ticket` and
`cause`, each named as a survivor is, its `relation` and `store`), and `selected` (each selected
ticket's `ticket`, `title`, `url`, `board` and `reasons`). A failing check writes none and removes a stale one. `groom publish` keeps it beside
`plan.json` and `receipts.json`.

**The `groom` record** is `groom publish`'s to write, through `onefollowup::formats::groom`:
`<namespace>.groom` (`orchestrator.groom` by default) set to `{"schema_version": 1, "batch",
"verified_at", "verdict", "repository", "commit", "evidence_paths", "content_digest",
"overlap_comments": [{"id", "edited_at"}]}`; its `verdict` may be `regressed`, a value schema 1
gains, so no ticket is verified again because of it. `content_digest` is `sha256:<hex>` over the title
and the content as the store reads it, without its metadata block, so recording never makes a
ticket look changed; comments are not in it. `overlap_comments` holds each comment, not
grooming's own, that prepare read for the ticket created or last edited inside the overlap
before `verified_at`, by id and last-edited time (created time when never edited).

**Publish.** `groom publish --batch <B>` sends what the batch's `plan.json` holds, refusing (exit 2)
a batch no passing check planned. Before its first store operation it writes `receipts.json`:
every ticket of the plan with what publish does with it, the `groom` record its write carries
(its `verified_at`, `content_digest` and `overlap_comments` taken from the batch), and whether its
verdict is **definitely outdated** — `fixed` or `obsolete` at `high` confidence, its
`deciding_commit` verified an ancestor of the fetched default branch in its clone. From then on
`receipts.json` and `plan.json` are all a re-run reads.

1. The batch is admitted at the store's chokepoint (`Store::admit_batch`, where the quota
   governor waits until its estimate admits the status read and the closes together — reserving
   nothing, each request still admitted on its own as it is sent), then **one batched status
   read** across boards of the tickets to close or fold, so no governor wait falls between that
   read and the closes.
2. **One `update-many` per board written**, as the store takes one source per batch write, every
   board's before any comment; a board whose writes are refused stops no other board's, and its
   tickets are receipted refused, never as written. A ticket that read finds at a non-claimable open status (the
   `proposal` or `deferred` role's, or one no role maps: Draft, Backlog, Unknown) is closed:
   `fixed` at the `done` role's status, `obsolete` at the `cancelled` role's, a duplicate by the
   store's duplicate close (`cancelled` with a `duplicate` link to its survivor; on GitHub, closed
   as `DUPLICATE` and marked on the survivor's timeline). A ticket still at the `accepted` role's
   status (Todo) is closed only on a definitely-outdated verdict, and never folded. Each close is
   held to the version the status read found. The same call sets every verified ticket's
   `groom` record through the store's metadata set, which keeps every other key. A reopen is a
   version-held move to the `proposal` role's status in the same call, with its `regressed`
   record, made only when the status read — which, in a pass planning a reopen, also reads the
   tickets' comments, as a re-run's does, so it costs no further call — finds it still where
   grooming closed it, holding the record grooming closed it with, and no person acted on it
   since (Reopening, above); otherwise it is left for a person as `reopen-person-acted`,
   unchanged and uncommented.
   Then, the verify loop's own store calls, each made only when the plan holds such an edge:
   **one `task parent set-many`** of the batch's `store: parent` edges and **one `task link
   add-many`** of its `link` edges (a link's type being the relation's name), each edge
   receipted as the verify loop receipts one — `written`, `exists` (already held, a parent
   `unchanged` among it) or failed with why — and sent again by a re-run until it lands.
3. **One `comment add-many` per board written**, built from those writes' receipts: an evidence comment on each
   ticket shown closed, then each survivor's **consolidation comment**, once every duplicate of
   its cluster is settled, carrying each closed duplicate's distinct evidence and link, naming
   only the duplicates shown closed, and saying when the survivor is Todo, Queued, In
   Progress or In Review. A survivor with none closed gets none. A reopened ticket gets its
   reopen comment, and a recorded ticket whose `keep` carried new evidence one comment carrying
   it, unless it already holds a grooming comment whose marker carries that evidence's digest
   (which prepare's batched comment read returns).

**Left for a person.** Any other ticket that read finds — Todo short of definitely outdated,
Queued, In Progress, In Review, no longer open, or changed after the read so its held close is refused —
gets no comment, status, duplicate link or `groom` key, is receipted as left, and keeps its older
record, so the next pass selects it again. Kept tickets get no comment, and no body text or other
metadata key changes. `report.md` and `report.json` list every ticket with a closing or duplicate
verdict that check or publish left open — a Todo duplicate, one below `high` confidence and a
skipped duplicate included — with its status, verdict, confidence, deciding commit, evidence and
any survivor. Grooming closes only tickets nobody can claim, or Todo tickets definitely
outdated, and needs no undo. Accepted residuals, which nothing reopens: on a destination that
cannot hold a write to its version, a Backlog ticket moved to Queued, In Progress or In Review by
hand between the status read and its close is closed, and a claim made on a definitely-outdated Todo
ticket in that moment is overwritten.

**A re-run reads the receipts** and sends only what none confirms. A close no receipt confirms —
never sent, refused, or its answer lost — is re-read in the same order before the writes still
sent, and left for a person unless that read still admits it; a read finding the ticket at its
planned close holding this batch's record confirms a close whose answer was lost. The re-run's
read also reads the comments of every ticket owed one, a survivor whose duplicates' closes that
read may confirm included, so a comment whose answer was lost is
receipted rather than posted again: a closed ticket gets its comment once, a survivor its
consolidation comment once. Every close is sent before any comment about it, so no ticket is
ever open with a comment saying it was closed, and a closed ticket lacks its comment only until
the batch or its re-run finishes. A record is written only in the `update-many` carrying its
ticket's outcome, so a batch never published moves no record, an interrupted or refused publish
moves exactly the receipted tickets', and a ticket whose write failed never gets a newer record
from a later item.

Publish's status read and read-back each stay one call across boards; its `update-many` and
comment `add-many` are one call per board written, as the store takes one source per batch write.

**The read-back**, one batched read across boards of every ticket changed, holds each closed ticket to its
status category, duplicate link, comment and record, each recorded ticket to its record, and each
survivor to its comment; a ticket left for a person is expected unchanged and never read as a
mismatch. A closed ticket's issue closing, beyond its card, rests on the store: onetaskgraph's
terminal status write closes the issue, and its duplicate close reads `cancelled`. A read reports
one status per ticket, so the read-back cannot see an issue left open under a terminal card.

**Grooming comments.** `groom.comment_template` renders the visible part of each, with `comment`:
`batch`, `verdict` (`fixed`, `obsolete`, `duplicate` or `survivor`; `regressed` on a reopened
ticket, `keep` on a kept one's new evidence), `ticket`, `title` and `url`; on a closed, reopened
or kept ticket `confidence`, `evidence`, `deciding_commit`, `repository`, `commit`,
`evidence_paths`, `root_cause`, `kind`, `new_evidence` (a kept ticket's), `closed` (on a reopen,
the record grooming closed it with: `batch`, `verdict`, `repository`, `commit`), `fix_check`
(on a close or reopen its fix check decided, that check's `outcome`, `evidence`, `repository`
and `commit`; else null) and, for a duplicate, `survivor` (`ticket`, `title`, `url`); on a
survivor `status` (its status name), `claimed_as` (`todo`, `queued`, `in-progress`, `in-review` or
none), `duplicates` (each closed one's `ticket`, `title`, `url`, `root_cause` and `evidence_paths`) and
`evidence` (their distinct evidence). onefollowup appends a blank line and the marker
`<!-- <namespace>:follow-up-comment run="<batch>" kind="groom" verdict="<verdict>" -->` — on a
new-evidence comment `<!-- <namespace>:follow-up-comment run="<batch>" kind="groom"
verdict="keep" evidence="sha256:<hex>" -->`, the digest of that evidence's text, trimmed —
which names no root cause, so `comments gather` leaves a grooming comment out as maintenance, never as
a person's to answer. Every comment a run could post is rendered before its first store
operation, so a template that cannot render, or writes a marker itself, is refused (exit 2)
before any ticket is closed.

## Record formats

Every record is declared once as a Rust type in `onefollowup::formats` with its parse and
render, and each reads and writes **only its current schema**, refusing any other with an
error naming the format, the schema found and the schema it reads. There is no migration.
The formats are those on boards and disks today, so nothing already written is rewritten;
the batch id stands where they say `run`.

| Format | Schema | Where |
|---|---|---|
| Ticket record | 14 | The ticket's `<namespace>.follow-up` metadata. Optional keys onefollowup adds within 14, each omitted when empty: `draft_sources` (qualified draft id → `author <kind>`, then `; node <node>` and `; member <member>` where the draft names them; written by onefollowup from each draft, after `drafts`), `transcripts` (qualified draft id → the command that reads its turns; written by onefollowup, after `draft_sources`), `witnesses` (`["<origin> <path>:<line> at <commit>"]`, the origin a key of `basis` and the commit the one `basis` holds for it; written by the verifying agent, after `basis`), `kind`, `fields`, `edges` (`[{"relation", "to"}]`), `board_assignee`, `impact` (rubric impact-line label → value; written by the verifying agent, required of an estimated kind's ticket, the one input its priority is estimated from, and kept whole; a bound copy or re-estimate of a record without it writes what the legacy read of its body found) and `projected` (projection name → rendered value; written by onefollowup alone at `ticket copy` and `publish`, and refused in an authored record). The names, shapes and order of `draft_sources`, `transcripts` and `witnesses` are those of the schema-15 records an orchestrator's `followups` board held, relabelled 14, whose `metadata_fields` read them: never rename one. |
| Draft record | 1 | A draft's `<namespace>.follow-up-draft` metadata. |
| Comment markers | — | `<!-- <namespace>:follow-up-comment run="…" root_cause="…" -->`, the last line of an evidence comment or (with `kind="reply" answers="…" verdict="…"`) a reply, which alone names the comment's owner and kind; a grooming comment's `<!-- <namespace>:follow-up-comment run="…" kind="groom" verdict="…" -->`, which names no root cause, its `verdict` also `regressed` or `keep`, and a new-evidence comment's marker adding `evidence="sha256:<hex>"`; the quoted-comment and feedback anchors. |
| Receipt journal | 3 | `receipts/<batch>.jsonl`, one line per write outcome. A line kind onefollowup adds within 3, written only when `publish` finds an evidence comment's target expired: `reopen` (its `root_cause`, `action` of `written`, `confirmed`, `left` or `failed`, the `version` written, and its `error`). Two line kinds onefollowup adds within 3, written only under relations or an assignee: `relate` (an edge's `relation`, `store`, `from`, `to`, `to_card`, `derived`, `action` of `written`, `exists` or `failed`, and its `error`) and `assign` (the `assignee`, the `when` it was held to, `action` of `written`, `held` or `failed`, and its `error`, `assignee-held` when a person's assignment stood). One local record kind within 3, written only when `publish` withholds a write: `boundary-refused`, a copy's or comment's `error` of that kind carrying `boundary` (`destination`, `surface`, `terms`) — kept on this host, never sent (Recovering refused writes, above). Three error kinds within 3, written only when `publish` holds a write to the board: `reassigned-away`, `awaiting-takeover` and `owning-runs-shortened`, each resent by a later `publish`. A journal written before it reads unchanged. |
| Dispositions | 2 | `dispositions/<batch>.json`; each entry may carry `kind`, which `check` requires, and from 2 `dismissed` (`[{"item", "reason"}]`, the duplicate candidates it dismisses), omitted when empty. Schema 1, the same without `dismissed`, is still read, and written back as 2. |
| Carried dispositions | 2 | `dispositions/<batch>.carried.json`; its entries are the dispositions' own, and schema 1 is still read. |
| Responses | 3 | `feedback/<batch>/<stamp>.responses.json`. |
| Snapshot | 3 | `feedback/.snapshots/<stamp>/snapshot.json`, with its `launched.json` (1); with more than one board group, each group's view under `groups/<group>/` holds a `snapshot.json` and `gathering.json` of the same schemas, cut to its items. An item's `snapshot_id` names its file under the snapshot's `last-written/`, and its `version` the version its batch's receipts last recorded. From 3: `unanswered` (each comment no batch was selected to answer: `item`, `comment`, `url`, `last_changed`, `reason`) and an item's `takeover` (true for one under takeover), each omitted when empty. |
| Gathering | 2 | `feedback/.snapshots/<stamp>/gathering.json`, new in onefollowup: each destination's comments-since listing with the tasks it listed and their projected fields, what onefollowup last wrote to each selected item (`stored_as` null where it is the listed task, no drafts-source copy standing), and — under a rollup — the relations and related tickets read. From 2: `history` (each destination's takeover tickets' whole comment history) and `takeovers` (the tickets under takeover, as listed), each omitted when empty. |
| Watermark | 1 | `feedback/.watermark-<board>.json`. |
| Pending writes | 1 | `feedback/pending.json`. |
| Existing tickets | 1 | `existing-tickets.json`. |
| Outbox | 1 | `outbox/<batch>.json`: the staged writes `publish` sends. |
| Groom record | 1 | A groomed ticket's `<namespace>.groom` metadata (Grooming, above), keyed `schema_version`; its `verdict` may be `regressed`, which 1 gains. |
| Expiry record | 1 | A ticket's `<namespace>.expiry` metadata (Expiry, under Grooming above), keyed `schema_version`: `{"schema_version": 1, "expired_at", "latest_evidence_at", "by", "reopened_at"}`, each time RFC 3339, `by` a non-empty grooming batch id or another writer's label, `reopened_at` null until evidence reopens the ticket; unknown keys and other schemas are refused, and an unreadable one is never reopened. Grooming writes it on an expiry, `publish` sets `reopened_at`, and any writer may put it on a ticket it closed for no recent evidence. |
| Evidence record | 1 | A ticket's `<namespace>.evidence` metadata, keyed `schema_version`: `{"schema_version": 1, "latest_evidence_at"}`, unknown keys and other schemas refused. Grooming alone writes it, in the same `update-many` entry as a `groom` record. |
| Verdict record | 2 | `groom/<batch>/<shard>/verdicts.jsonl`, one per line, keyed `schema_version`. From 2: `caused_by`, `new_evidence` and the verdict `regressed`; schema 1 is refused. |
| Fix check request | 1 | A kind's `fix_check` command's stdin (Grooming, above), keyed `schema_version`. |
| Fix check answer | 1 | A kind's `fix_check` command's stdout, keyed `schema_version`. |
| Fix check record | 1 | `groom/<batch>/fix-checks.jsonl`, one answer per line as prepare recorded it, keyed `schema_version`. |
| Grooming selection request | 1 | `groom.select_command`'s stdin (Grooming, above), keyed `schema_version`. |
| Grooming selection answer | 1 | `groom.select_command`'s stdout (Grooming, above), keyed `schema_version`. |
| Grooming batch, snapshot and plan | 3 | `groom/<batch>/batch.json`, its snapshots (`snapshot.json`, or `snapshot-<group>.json` per board group) and `plan.json`, onefollowup's own working files, keyed `schema_version`, and prepare's result's `schema_version`. From 3: the batch's `expiring` (each ticket it expires: `ticket`, `title`, `url`, `status`, `protection`, `version`, `latest_evidence_at`, `decided_from`) and `open_expired` (each listed open ticket whose expiry record it marks reopened: `ticket`, `version`, `record`), a selected ticket's `evidence_at` (the evidence record its write carries), and the plan's `expired`, each omitted when empty; schema 2 is refused. From 2: the batch's `boards` (`source`, `group`, `snapshot`) and each shard's `source` and `snapshot`, and the snapshot's `group` and `sources`; schema 1 is refused. Optional members onefollowup adds within 2, each omitted when empty: a snapshot ticket's `kind` and `fields`; a selected ticket's `kind`, `url`, `fix_check` (its kind declares one), `reopen` (a candidate's `record`, `groomed` and `person_acted`), `edges` (`[{"relation", "to"}]`) and `evidence_posted` (the digests its grooming comments carry); the plan's `reopened` and `edges` (`[{"ticket", "cause", "relation", "store"}]`), and a plan entry's `fix_check`, `candidate` and `new_evidence`. |
| Grooming receipts and report | 1 | `groom/<batch>/receipts.json`, what `groom publish` sent and heard back, and `report.json`, what it did, beside `report.md`; keyed `schema_version`. Within 1, an action `reopen` and an outcome `reopened`; written only under expiry, the verdict `expired`, the action `expire`, a ticket's `expiry`, `listed_version` and `evidence`, and the receipts' `reopened` (each `open` ticket marked and its `outcome`); and optional members each omitted when empty: a ticket's `fix_check` (its recorded answer), `closed` (the record grooming closed it with) and `kind`, and the receipts' and report's `edges` (each `edge` and its `outcome`, the verify loop's `relate` receipt). |
| Governor state | 1 | `<governor.state_dir>/<backend kind>.json`: the quota governor's host-level state (The quota governor, above). A file of another schema, or one that cannot be read, is read as no history and replaced, never refused. |
| Batch state | 1 | `state/<batch>.json`: onefollowup's own working file — the input set, prepare's reads and each publish. An optional member onefollowup adds within 1: `relations` (prepare's `task relations` read of the tickets it found), omitted when empty; on each publish, `checked` (each write's digest as the passing `check` that held it computed it, a copy's taken over its ticket file), omitted for a record written before it; and on each input, `author` (a draft's source, as `draft_sources` holds it) and `transcript`, each omitted when absent. |

## Development

`just bootstrap` from a clean clone, then `just check`, the deterministic gate; `just --list`
names every recipe.
