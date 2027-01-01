//! GitHub on 127.0.0.1, as far as one `onefollowup publish` of evidence comments to a GitHub
//! Projects destination asks of it: `GET /rate_limit`, and `POST /graphql` answering the
//! documents that path sends, told apart by what each document selects. Several boards share
//! one server, each a project of its own owner, as several destinations share one token.
//!
//! Serving generated boards ([`LoopbackGitHub::serving`]), it answers what one `onefollowup
//! prepare` asks instead — the find's batched search rounds, the detail and relation reads —
//! from them (`loopback_boards`), charging each request as its [`Pricing`] says, telling the
//! request what it cost in the `actualCost` it selects, and reporting what is left through the
//! `x-ratelimit-*` headers every response carries and `GET /rate_limit`, each window rolling
//! over to a whole allowance at its reset.
//!
//! A token can be shared ([`LoopbackGitHub::sharing`]) as GitHub was measured answering one:
//! from two windows of 5,000 points with different resets, interleaved request by request —
//! every response and every rate-limit read answered by the next window in turn — while other
//! work spends both at a steady rate in real time.
//!
//! Serving no boards, it answers a publish of evidence comments to single issues and a read of
//! those issues with every comment added to each, and can be told to go wrong at its HTTP
//! boundary as GitHub does ([`Faults`]): refuse reads or writes with HTTP 403, or take a
//! comment and never answer the request, as a connection lost mid-write leaves one.
//!
//! Filing ([`LoopbackGitHub::filing`]), it also takes what one `onefollowup publish` writes to
//! the boards (`loopback_boards::Filed`), and dates every response as GitHub does, which is what
//! lets a read spell an item's version.
//!
//! Commenting ([`LoopbackGitHub::commenting`]), it answers one comment pass and its answering
//! agent from a board whose Host and Owning runs text fields project each ticket record's
//! owner (`loopback_comments`), every request at its published price.
//!
//! Every loopback also takes image uploads as GitHub's uploads host does
//! (`POST /user-attachments/assets`, after `GET /repos/{owner}/{repo}` names the repository's
//! numeric id), serving each at a URL of its own origin, and records each ([`Upload`]).
//!
//! Grown from the loopback `crates/onefollowup/tests/governor_loopback.rs` serves in process;
//! onetaskgraph's own loopback board is not published for other repositories to use.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use onetaskgraph_github_projects::graphql as documents;
use serde_json::{Value, json};

pub use crate::loopback_wire::Received;
use crate::loopback_wire::{Flight, name_of};

/// GitHub's rate-limit state the loopback reports: GraphQL `remaining` of 5,000 until `reset`
/// (seconds since the epoch), every GraphQL request it answers taking `charge` from it.
#[derive(Debug, Clone, Copy)]
pub struct Quota {
    pub remaining: u64,
    pub reset: i64,
    pub charge: u64,
}

/// One token GitHub answers from several GraphQL windows in turn, `(remaining, reset)` each,
/// which other work spends at `others_per_minute` points a minute, shared evenly among them.
#[derive(Debug, Clone)]
pub struct Shared {
    pub windows: Vec<(u64, i64)>,
    pub others_per_minute: f64,
}

/// What runs before a GraphQL request is answered, told its document's name and its variables.
pub type Before = Arc<dyn Fn(&str, &Value) + Send + Sync>;

/// What each GraphQL request a loopback serving boards takes from the quota.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pricing {
    /// Its price by GitHub's published calculation.
    Published,
    /// The first search round at this many points, a board whose find is dear; every other
    /// request at its published price.
    FirstSearchAt(u64),
    /// The points GitHub charged, and the seconds it took, for the recorded real request of the
    /// same document and page sizes (`recorded`); a rate-limit read at the seconds GitHub took
    /// for one.
    Recorded,
    /// [`Self::Recorded`], a search round whose mix of page sizes no recorded round sent at the
    /// dearest recorded round's points and seconds: what a batch of another size asks after its
    /// first round is a mix of its own.
    RecordedOrDearest,
    /// A read as [`Self::Recorded`] prices it where a real request of its binding was recorded,
    /// else at its published price and the seconds of the recorded single-issue read; a write
    /// at its published price — a mutation's point — and no seconds, which the recorded run's
    /// writes took in all and a journey charges itself.
    Filing,
}

#[derive(Default)]
struct Held {
    received: Vec<Received>,
    comments: u64,
    /// Each comment added to an issue, by the issue: on the single-issue loopback.
    added: std::collections::HashMap<String, Vec<Value>>,
    /// How the single-issue loopback goes wrong.
    faults: Faults,
    /// Every request answered, as the boards' pricing charged it.
    charged: Vec<Charged>,
    /// Generated boards answering board-scoped searches and node reads, and how each request
    /// is priced; none for the single-issue loopback the publish journeys use.
    boards: Option<(Arc<Vec<crate::loopback_boards::Board>>, Pricing)>,
    /// Whether a search round was answered yet.
    searched: bool,
    /// How long each window lasts once the first resets, in seconds; an hour when 0.
    period: i64,
    /// What publish wrote, on a filing loopback.
    filed: Option<crate::loopback_boards::Filed>,
    /// The board a comment pass reads and writes, on a commenting loopback.
    commenting: Option<crate::loopback_comments::Ledger>,
    /// The project id of each board of a filing loopback that refuses every write.
    refusing: Vec<String>,
    /// The project ids each request of `received` would write to, on a filing loopback: none
    /// for a read.
    written: Vec<Vec<String>>,
    /// Every image uploaded, in order.
    uploads: Vec<Upload>,
    /// What runs before each GraphQL request is answered.
    before: Option<Before>,
    /// The share of its charged seconds each request's answer is held for.
    pace: f64,
}

/// One image GitHub's uploads host took: what the upload named and carried, and the URL it
/// answered it is served at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upload {
    pub name: String,
    pub content_type: String,
    pub repository_id: String,
    pub bytes: Vec<u8>,
    pub url: String,
}

/// One request the loopback answered, as it charged it.
#[derive(Debug, Clone)]
pub struct Charged {
    /// The onetaskgraph document it sent, by name, or `rate_limit` for the REST read.
    pub document: String,
    /// The variables it sent; none for the REST read.
    pub variables: Value,
    /// What it took from the quota, in points (0 for the REST read, which GraphQL's
    /// allowance does not meter).
    pub points: u64,
    /// The seconds GitHub takes to answer it, as its pricing says: charged, never slept but
    /// for the share of them a paced loopback holds its answer ([`LoopbackGitHub::pace`]).
    pub seconds: f64,
    /// When it was received, and when its answer went out.
    pub began: Instant,
    pub ended: Instant,
    /// The issue rows its answer held.
    pub rows: u64,
    /// The searches (aliased search slots) it asked, by their text.
    pub searches: Vec<String>,
    /// The GraphQL window that answered it, and what that window had left once it had.
    pub window: usize,
    pub remaining: u64,
}

/// One GraphQL window as the loopback holds it.
#[derive(Debug, Clone, Copy)]
pub struct Window {
    pub remaining: u64,
    pub reset: i64,
    /// What other work has spent of it, in all.
    pub others: u64,
}

/// The token's windows, the next to answer, and other work's spend.
struct Token {
    windows: Vec<Window>,
    turn: usize,
    others_per_minute: f64,
    /// When other work's spend was last taken, and what of a point each window still owes.
    burned_at: Instant,
    owed: Vec<f64>,
    /// What every GraphQL request takes, on the single-issue loopback.
    charge: u64,
}

impl Token {
    fn single(quota: Quota) -> Self {
        Self {
            windows: vec![Window {
                remaining: quota.remaining,
                reset: quota.reset,
                others: 0,
            }],
            turn: 0,
            others_per_minute: 0.0,
            burned_at: Instant::now(),
            owed: vec![0.0],
            charge: quota.charge,
        }
    }

    fn shared(shared: &Shared) -> Self {
        Self {
            windows: shared
                .windows
                .iter()
                .map(|(remaining, reset)| Window {
                    remaining: *remaining,
                    reset: *reset,
                    others: 0,
                })
                .collect(),
            turn: 0,
            others_per_minute: shared.others_per_minute,
            burned_at: Instant::now(),
            owed: vec![0.0; shared.windows.len()],
            charge: 0,
        }
    }

    /// The windows as GitHub would report them now: other work's spend since it was last
    /// taken taken from each, and — where `roll` — a window past its reset a fresh one, the
    /// whole allowance left until its period on.
    fn now(&mut self, period: i64, roll: bool) {
        let spent = self.burned_at.elapsed().as_secs_f64() * self.others_per_minute / 60.0;
        self.burned_at = Instant::now();
        let share = spent / self.windows.len() as f64;
        let now = chrono::Utc::now().timestamp();
        for (window, owed) in self.windows.iter_mut().zip(&mut self.owed) {
            while roll && window.reset <= now {
                window.remaining = 5000;
                window.reset += period;
            }
            *owed += share;
            let whole = owed.floor();
            *owed -= whole;
            let whole = whole as u64;
            window.others += whole.min(window.remaining);
            window.remaining = window.remaining.saturating_sub(whole);
        }
    }

    /// The window that answers next, in turn.
    fn next(&mut self) -> usize {
        let window = self.turn % self.windows.len();
        self.turn += 1;
        window
    }
}

/// How the single-issue loopback goes wrong, at its HTTP boundary.
#[derive(Debug, Clone, Copy, Default)]
pub struct Faults {
    /// Refuse every read of an issue with HTTP 403.
    pub refuse_reads: bool,
    /// Refuse every mutation with HTTP 403, writing nothing.
    pub refuse_writes: bool,
    /// Take each comment a mutation adds, then never answer it.
    pub stall_writes: bool,
}

/// The loopback GitHub.
pub struct LoopbackGitHub {
    pub port: u16,
    held: Arc<Mutex<Held>>,
    token: Arc<Mutex<Token>>,
    /// The GraphQL requests it has in flight.
    pub flight: Arc<Flight>,
}

impl LoopbackGitHub {
    pub fn start(quota: Quota) -> Self {
        Self::listening(Token::single(quota), Held::default())
    }

    /// A loopback answering board-scoped searches and node reads from `boards`, each GraphQL
    /// request priced by `pricing` and its window rolling over to a whole allowance, an hour
    /// on, at each reset.
    pub fn serving(
        quota: Quota,
        boards: Vec<crate::loopback_boards::Board>,
        pricing: Pricing,
    ) -> Self {
        Self::listening(
            Token::single(quota),
            Held {
                boards: Some((Arc::new(boards), pricing)),
                ..Held::default()
            },
        )
    }

    /// [`Self::serving`] `boards` on a token `shared` with other work, answered from its
    /// windows in turn.
    pub fn sharing(
        shared: &Shared,
        boards: Vec<crate::loopback_boards::Board>,
        pricing: Pricing,
    ) -> Self {
        Self::listening(
            Token::shared(shared),
            Held {
                boards: Some((Arc::new(boards), pricing)),
                ..Held::default()
            },
        )
    }

    /// [`Self::sharing`] `boards` as boards publish files to, priced by [`Pricing::Filing`],
    /// holding what `filed` says they already hold.
    pub fn filing(
        shared: &Shared,
        boards: Vec<crate::loopback_boards::Board>,
        filed: crate::loopback_boards::Filed,
    ) -> Self {
        Self::listening(
            Token::shared(shared),
            Held {
                boards: Some((Arc::new(boards), Pricing::Filing)),
                filed: Some(filed),
                ..Held::default()
            },
        )
    }

    /// A loopback answering what one comment pass and its answering agent ask of `ledger`'s
    /// board, every GraphQL request priced by [`Pricing::Published`] from a whole window.
    pub fn commenting(ledger: crate::loopback_comments::Ledger) -> Self {
        Self::listening(
            Token::single(Quota {
                remaining: 5000,
                reset: chrono::Utc::now().timestamp() + 3600,
                charge: 0,
            }),
            Held {
                boards: Some((Arc::new(Vec::new()), Pricing::Published)),
                commenting: Some(ledger),
                ..Held::default()
            },
        )
    }

    /// The commenting loopback's board as it stands.
    pub fn ledger(&self) -> crate::loopback_comments::Ledger {
        self.held
            .lock()
            .expect("the log")
            .commenting
            .clone()
            .expect("a commenting loopback")
    }

    /// Change the commenting loopback's board as a person or the index would, answering what
    /// `change` answers.
    pub fn edit_ledger<R>(
        &self,
        change: impl FnOnce(&mut crate::loopback_comments::Ledger) -> R,
    ) -> R {
        change(
            self.held
                .lock()
                .expect("the log")
                .commenting
                .as_mut()
                .expect("a commenting loopback"),
        )
    }

    /// The same loopback, each window after the first lasting `seconds` rather than an hour.
    pub fn with_period(self, seconds: i64) -> Self {
        self.held.lock().expect("the log").period = seconds;
        self
    }

    fn listening(token: Token, held: Held) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        let port = listener.local_addr().expect("its address").port();
        let held = Arc::new(Mutex::new(held));
        let token = Arc::new(Mutex::new(token));
        let flight = Arc::new(Flight::default());
        let (serving, quoting) = (Arc::clone(&held), Arc::clone(&token));
        let flying = Arc::clone(&flight);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                let (serving, quoting) = (Arc::clone(&serving), Arc::clone(&quoting));
                let flying = Arc::clone(&flying);
                std::thread::spawn(move || serve(stream, &serving, &quoting, &flying));
            }
        });
        Self {
            port,
            held,
            token,
            flight,
        }
    }

    /// Hold each answer, from now on, for `share` of the seconds it is charged, so requests
    /// overlap here as they would if GitHub took those seconds, `1 / share` times as fast.
    pub fn pace(&self, share: f64) {
        self.held.lock().expect("the log").pace = share;
    }

    /// Run `before` ahead of each GraphQL answer from now on.
    pub fn before_each(&self, before: Before) {
        self.held.lock().expect("the log").before = Some(before);
    }

    /// Go wrong as `faults` says from now on: the single-issue loopback, and a loopback serving
    /// boards for its reads alone.
    pub fn set_faults(&self, faults: Faults) {
        self.held.lock().expect("the log").faults = faults;
    }

    /// Refuse, from now on, every write to a board of `projects` — each a filing loopback's
    /// board, by its project id — with HTTP 403, writing nothing, as a tracker whose credential
    /// stopped taking writes answers; every other board, and every read, is answered as before.
    /// None refuses nothing again.
    pub fn refuse_writes_on(&self, projects: &[&str]) {
        self.held.lock().expect("the log").refusing =
            projects.iter().map(|one| (*one).to_owned()).collect();
    }

    /// The bodies of the comments added to the issue `id`, in order.
    pub fn comments_added(&self, id: &str) -> Vec<String> {
        self.held
            .lock()
            .expect("the log")
            .added
            .get(id)
            .map(|comments| {
                comments
                    .iter()
                    .map(|comment| comment["body"].as_str().unwrap_or_default().to_owned())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The GraphQL endpoint a source of this loopback names.
    pub fn endpoint(&self) -> String {
        format!("http://127.0.0.1:{}/graphql", self.port)
    }

    /// Each issue a filing loopback's publish created, by id, beside its board's project id.
    pub fn created(&self) -> Vec<(String, String)> {
        self.held
            .lock()
            .expect("the log")
            .filed
            .as_ref()
            .map(crate::loopback_boards::Filed::created)
            .unwrap_or_default()
    }

    /// Every image uploaded so far, in order.
    pub fn uploads(&self) -> Vec<Upload> {
        self.held.lock().expect("the log").uploads.clone()
    }

    pub fn received(&self) -> Vec<Received> {
        self.held.lock().expect("the log").received.clone()
    }

    /// Every GraphQL request a filing loopback received so far, a refused one too, beside the
    /// project id of each board it would write to — none for a read.
    pub fn addressed(&self) -> Vec<(Received, Vec<String>)> {
        let held = self.held.lock().expect("the log");
        held.received
            .iter()
            .cloned()
            .zip(held.written.iter().cloned())
            .collect()
    }

    /// Each issue publish created on the board of `project` that the board still holds, as it
    /// stands now, in the order created.
    pub fn held_on(&self, project: &str) -> Vec<crate::loopback_boards::Holding> {
        self.held
            .lock()
            .expect("the log")
            .filed
            .as_ref()
            .map(crate::loopback_boards::Filed::holds)
            .unwrap_or_default()
            .into_iter()
            .filter(|one| one.project == project)
            .collect()
    }

    /// Answer from `shared`'s windows from now on, other work spending them at its rate.
    pub fn share(&self, shared: &Shared) {
        *self.token.lock().expect("the token") = Token::shared(shared);
    }

    pub fn set_quota(&self, quota: Quota) {
        *self.token.lock().expect("the token") = Token::single(quota);
    }

    /// Every request answered so far, as charged: a loopback serving boards only.
    pub fn charged(&self) -> Vec<Charged> {
        self.held.lock().expect("the log").charged.clone()
    }

    /// Each window of the token now, other work's spend so far included.
    pub fn windows(&self) -> Vec<Window> {
        let period = {
            let held = self.held.lock().expect("the log");
            if held.period > 0 { held.period } else { 3600 }
        };
        let mut token = self.token.lock().expect("the token");
        token.now(period, true);
        token.windows.clone()
    }
}

/// Serve one connection, request after request, until the client closes it.
fn serve(
    stream: std::net::TcpStream,
    held: &Mutex<Held>,
    token: &Mutex<Token>,
    flight: &Arc<Flight>,
) {
    let mut writer = stream.try_clone().expect("a stream");
    let mut reader = BufReader::new(stream);
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        let mut length = 0;
        let mut host = String::new();
        loop {
            let mut header = String::new();
            if reader.read_line(&mut header).unwrap_or(0) == 0 {
                return;
            }
            if header == "\r\n" {
                break;
            }
            let lowered = header.to_lowercase();
            if let Some(value) = lowered.strip_prefix("content-length:") {
                length = value.trim().parse().unwrap_or(0);
            }
            if lowered.starts_with("host:") {
                host = header["host:".len()..].trim().to_owned();
            }
        }
        let mut body = vec![0; length];
        if reader.read_exact(&mut body).is_err() {
            return;
        }
        if let Some((content_type, bytes)) = attachment(&line, &host, body.clone(), held) {
            if write!(
                writer,
                "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\r\n",
                bytes.len()
            )
            .and_then(|()| writer.write_all(&bytes))
            .is_err()
            {
                return;
            }
            continue;
        }
        let (boards, period) = {
            let held = held.lock().expect("the log");
            (
                held.boards.clone(),
                if held.period > 0 { held.period } else { 3600 },
            )
        };
        let rate_limit = line.starts_with("GET /rate_limit");
        // A backend reads a repository's visibility over REST before it takes private content:
        // an `example-private` owner's repository is private, every other public.
        let repository = line
            .strip_prefix("GET /repos/")
            .and_then(|rest| rest.split_whitespace().next())
            .map(str::to_owned);
        // In flight from here until just before its answer is written, so a client reading the
        // answer never sends its next request while this one still counts.
        let flying = (!rate_limit && repository.is_none()).then(|| flight.take_off());
        let before = held.lock().expect("the log").before.clone();
        if let (Some(before), Some(_)) = (before, &flying) {
            let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let document = name_of(request["query"].as_str().unwrap_or_default());
            before(&document, &request["variables"]);
        }
        let began = Instant::now();
        let pace = held.lock().expect("the log").pace;
        let held_for = |seconds: f64| Duration::from_secs_f64(seconds * pace);
        let mut ended = began;
        // The window that answers this request, and what it has left once it has.
        let (answer, window) = if let Some(repository) = repository {
            let window = {
                let mut token = token.lock().expect("the token");
                token.now(period, boards.is_some());
                let at = token.next();
                token.windows[at]
            };
            held.lock().expect("the log").charged.push(Charged {
                document: "repository".to_owned(),
                variables: json!({"repository": repository}),
                points: 0,
                seconds: 0.0,
                began,
                ended,
                rows: 0,
                searches: Vec::new(),
                window: 0,
                remaining: window.remaining,
            });
            let visibility = if repository.starts_with("example-private/") {
                "private"
            } else {
                "public"
            };
            (
                json!({"id": 4242, "full_name": repository, "visibility": visibility}),
                window,
            )
        } else if rate_limit {
            let mut token = token.lock().expect("the token");
            token.now(period, boards.is_some());
            let at = token.next();
            let window = token.windows[at];
            if let Some((_, pricing)) = &boards {
                let seconds = match pricing {
                    Pricing::Recorded | Pricing::RecordedOrDearest => {
                        crate::recorded::rate_limit_seconds()
                    }
                    _ => 0.0,
                };
                ended = began + held_for(seconds);
                held.lock().expect("the log").charged.push(Charged {
                    document: "rate_limit".to_owned(),
                    variables: Value::Null,
                    points: 0,
                    seconds,
                    began,
                    ended,
                    rows: 0,
                    searches: Vec::new(),
                    window: at,
                    remaining: window.remaining,
                });
            }
            (
                json!({"resources": {
                    "graphql": {"limit": 5000, "used": 5000 - window.remaining, "remaining": window.remaining, "reset": window.reset},
                    "core": {"limit": 5000, "used": 0, "remaining": 5000, "reset": window.reset},
                }}),
                window,
            )
        } else {
            let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let received = Received {
                document: request["query"].as_str().unwrap_or_default().to_owned(),
                variables: request["variables"].clone(),
            };
            match &boards {
                Some((boards, pricing)) => {
                    let mut held = held.lock().expect("the log");
                    let held = &mut *held;
                    // A write to a board that refuses writes is received and refused whole,
                    // nothing of it written to any board.
                    let written = held
                        .filed
                        .as_ref()
                        .map(|filed| filed.written(boards, &received))
                        .unwrap_or_default();
                    held.written.push(written.clone());
                    if held.faults.refuse_reads
                        || written
                            .iter()
                            .any(|project| held.refusing.contains(project))
                    {
                        held.received.push(received);
                        let text =
                            r#"{"message":"Resource not accessible by personal access token"}"#;
                        if write!(
                            writer,
                            "HTTP/1.1 403 Forbidden\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{text}",
                            text.len()
                        )
                        .is_err()
                        {
                            return;
                        }
                        continue;
                    }
                    let answered = match (held.commenting.as_mut(), held.filed.as_mut()) {
                        (Some(ledger), _) => ledger.answer(&received, chrono::Utc::now()),
                        (None, Some(filed)) => {
                            let now = chrono::Utc::now()
                                .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
                            let mut answered = crate::loopback_boards::answer_filing(
                                boards, filed, &received, &now,
                            )
                            .unwrap_or_else(|| crate::loopback_boards::answer(boards, &received));
                            filed.overlay(&mut answered.answer);
                            answered
                        }
                        (None, None) => crate::loopback_boards::answer(boards, &received),
                    };
                    let searching = !answered.searches.is_empty();
                    let (points, seconds) = match pricing {
                        Pricing::FirstSearchAt(points) if searching && !held.searched => {
                            (*points, 0.0)
                        }
                        Pricing::Recorded => {
                            let price =
                                crate::recorded::price(&answered.document, &received.variables);
                            (price.points, price.seconds)
                        }
                        Pricing::RecordedOrDearest => {
                            let price = crate::recorded::price_or_dearest(
                                &answered.document,
                                &received.variables,
                            );
                            (price.points, price.seconds)
                        }
                        Pricing::Filing => {
                            let published = crate::graphql_cost::points(
                                &received.document,
                                &received.variables,
                            );
                            if crate::loopback_boards::writes(&answered.document) {
                                (published, 0.0)
                            } else {
                                let binding = crate::recorded::binding(
                                    &answered.document,
                                    &received.variables,
                                );
                                crate::recorded::price_of(&binding).map_or_else(
                                    || (published, crate::recorded::single_issue_seconds()),
                                    |price| (price.points, price.seconds),
                                )
                            }
                        }
                        _ => (
                            crate::graphql_cost::points(&received.document, &received.variables),
                            0.0,
                        ),
                    };
                    held.searched |= searching;
                    ended = began + held_for(seconds);
                    let (at, window) = {
                        let mut token = token.lock().expect("the token");
                        token.now(period, true);
                        let at = token.next();
                        let window = &mut token.windows[at];
                        window.remaining = window.remaining.saturating_sub(points);
                        (at, *window)
                    };
                    let mut answer = answered.answer;
                    // What GitHub says the request cost, where the document asks.
                    if documents::without_reported_cost(&received.document).is_some() {
                        documents::answer_reported_cost(&mut answer["data"], points);
                    }
                    held.charged.push(Charged {
                        document: answered.document,
                        variables: received.variables.clone(),
                        points,
                        seconds,
                        began,
                        ended,
                        rows: answered.rows,
                        searches: answered.searches,
                        window: at,
                        remaining: window.remaining,
                    });
                    held.received.push(received);
                    (answer, window)
                }
                None => {
                    let window = {
                        let mut token = token.lock().expect("the token");
                        let charge = token.charge;
                        let window = &mut token.windows[0];
                        window.remaining = window.remaining.saturating_sub(charge);
                        *window
                    };
                    let mut held = held.lock().expect("the log");
                    held.received.push(received.clone());
                    let writes = received.document.trim_start().starts_with("mutation");
                    let refused = if writes {
                        held.faults.refuse_writes
                    } else {
                        held.faults.refuse_reads
                    };
                    if refused {
                        drop(held);
                        let text = r#"{"message":"Resource not accessible by integration"}"#;
                        if write!(
                            writer,
                            "HTTP/1.1 403 Forbidden\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{text}",
                            text.len()
                        )
                        .is_err()
                        {
                            return;
                        }
                        continue;
                    }
                    let answer = graphql(&received, &mut held);
                    if writes && held.faults.stall_writes {
                        // The write is taken; its answer never comes, until the client goes.
                        drop(held);
                        loop {
                            std::thread::sleep(std::time::Duration::from_secs(1));
                        }
                    }
                    (answer, window)
                }
            }
        };
        let text = answer.to_string();
        std::thread::sleep(ended.saturating_duration_since(Instant::now()));
        drop(flying);
        // Filing or commenting, every response is dated as GitHub dates one: a read spells an item's version
        // only once its last change is a minute older than the response.
        let stamped = {
            let held = held.lock().expect("the log");
            held.filed.is_some() || held.commenting.is_some()
        };
        let dated = if stamped {
            format!(
                "Date: {}\r\n",
                chrono::Utc::now().format("%a, %d %b %Y %H:%M:%S GMT")
            )
        } else {
            String::new()
        };
        // Serving boards, every GraphQL answer carries the rate-limit headers GitHub sends on
        // each response, of the window that answered it: the governor reads its windows there.
        let limits = if boards.is_some() && !rate_limit {
            format!(
                "x-ratelimit-limit: 5000\r\nx-ratelimit-remaining: {}\r\nx-ratelimit-used: {}\r\nx-ratelimit-reset: {}\r\nx-ratelimit-resource: graphql\r\n",
                window.remaining,
                5000 - window.remaining,
                window.reset
            )
        } else {
            String::new()
        };
        if write!(
            writer,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n{dated}{limits}Content-Length: {}\r\n\r\n{text}",
            text.len()
        )
        .is_err()
        {
            return;
        }
    }
}

/// Answer the request `line` when it is one to GitHub's uploads host or one reading what it
/// serves, as `(content type, body)`: an upload, `POST /user-attachments/assets` with its
/// `name`, `content_type` and `repository_id` and the image's bytes as its body, is recorded and
/// answered the URL — on `host` — it is served at; a read of that URL answers the bytes. Any
/// other request is not this function's to answer.
fn attachment(
    line: &str,
    host: &str,
    body: Vec<u8>,
    held: &Mutex<Held>,
) -> Option<(String, Vec<u8>)> {
    const PATH: &str = "/user-attachments/assets";
    let mut parts = line.split_whitespace();
    let (method, target) = (parts.next()?, parts.next()?);
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut held = held.lock().expect("the log");
    if method == "POST" && path == PATH {
        let asked = |key: &str| {
            query
                .split('&')
                .filter_map(|pair| pair.split_once('='))
                .find(|(name, _)| *name == key)
                .map(|(_, value)| value.replace("%2F", "/"))
                .unwrap_or_default()
        };
        let url = format!("http://{host}{PATH}/{}", held.uploads.len() + 1);
        held.uploads.push(Upload {
            name: asked("name"),
            content_type: asked("content_type"),
            repository_id: asked("repository_id"),
            bytes: body,
            url: url.clone(),
        });
        return Some((
            "application/json".to_owned(),
            json!({"url": url}).to_string().into_bytes(),
        ));
    }
    if method == "GET" && path.starts_with(&format!("{PATH}/")) {
        let url = format!("http://{host}{path}");
        let upload = held.uploads.iter().find(|upload| upload.url == url)?;
        return Some((upload.content_type.clone(), upload.bytes.clone()));
    }
    None
}

/// Add the comment `input` asks for, and answer what `addComment` answers.
fn add_comment(input: &Value, held: &mut Held) -> Value {
    let subject = input["subjectId"].as_str().unwrap_or_default().to_owned();
    held.comments += 1;
    let node = json!({
        "id": format!("IC_{}", held.comments),
        "databaseId": held.comments,
        "url": format!("https://github.com/example/widgets/issues/1#issuecomment-{}", held.comments),
        "author": {"__typename": "User", "login": "follow-up-bot"},
        "body": input["body"].clone(),
        "createdAt": "2026-11-22T00:00:00Z",
        "updatedAt": "2026-11-22T00:00:00Z",
        "lastEditedAt": null,
    });
    held.added
        .entry(subject.clone())
        .or_default()
        .push(node.clone());
    json!({"subject": {"id": subject}, "commentEdge": {"node": node}})
}

/// The issue `id` as a read of it answers, with every comment added to it when `comments`.
fn read_issue(id: &str, comments: bool, held: &Held) -> Value {
    let mut node = issue(id);
    if comments {
        let added = held.added.get(id).cloned().unwrap_or_default();
        node["commentCount"] = json!({"totalCount": added.len()});
        node["comments"] = json!({
            "nodes": added,
            "pageInfo": {"hasNextPage": false, "endCursor": null},
        });
    }
    node
}

/// The answer to one GraphQL request.
fn graphql(received: &Received, held: &mut Held) -> Value {
    let variables = &received.variables;
    match crate::loopback_boards::name_of(&received.document).as_str() {
        "ADD_COMMENTS" => {
            let mut answered = serde_json::Map::new();
            for slot in 0..onetaskgraph_github_projects::COMMENT_BATCH {
                if variables[format!("send{slot}")] == true {
                    let input = variables[format!("comment{slot}")].clone();
                    answered.insert(format!("comment{slot}"), add_comment(&input, held));
                }
            }
            return json!({"data": answered});
        }
        "ISSUE_DETAILS" => {
            let comments = variables["comments"] != false;
            let mut answered = serde_json::Map::new();
            for slot in 0..onetaskgraph_github_projects::DETAIL_BATCH {
                let id = variables[format!("id{slot}")].as_str().unwrap_or_default();
                answered.insert(format!("i{slot}"), read_issue(id, comments, held));
            }
            return json!({"data": answered});
        }
        "ISSUE_DETAIL" => {
            let id = variables["id"].as_str().unwrap_or_default();
            return json!({"data": {"node": read_issue(id, true, held)}});
        }
        _ => {}
    }
    if received.adds_comment() {
        let input = variables["input"].clone();
        return json!({"data": {"addComment": add_comment(&input, held)}});
    }
    if received.document.contains("node(id:$id)") {
        let id = variables["id"].as_str().unwrap_or_default();
        return json!({"data": {"node": issue(id)}});
    }
    json!({"data": null, "errors": [{"type": "NOT_FOUND", "message": "Could not resolve to a node"}]})
}

/// The board every issue of the loopback is on: project 7, with a Status field.
fn board() -> Value {
    json!({"id": "PVT_board", "number": 7})
}

fn status_field() -> Value {
    json!({"__typename": "ProjectV2SingleSelectField", "id": "F_status", "name": "Status", "options": [
        {"id": "O_backlog", "name": "Backlog"},
        {"id": "O_todo", "name": "Todo"},
        {"id": "O_progress", "name": "In Progress"},
        {"id": "O_done", "name": "Done"},
    ]})
}

/// The issue `id`, open, in the Backlog of the board.
fn issue(id: &str) -> Value {
    json!({
        "__typename": "Issue",
        "id": id,
        "number": 1,
        "title": "widgets: the export dialog drops unicode titles",
        "body": "The export dialog drops unicode titles.",
        "url": "https://github.com/example/widgets/issues/1",
        "createdAt": "2026-10-01T00:00:00Z",
        "updatedAt": "2026-10-01T00:00:00Z",
        "state": "OPEN",
        "stateReason": null,
        "repository": {"nameWithOwner": "example/widgets"},
        "parent": null,
        "subIssuesSummary": {"total": 0},
        "commentCount": {"totalCount": 0},
        "relationshipEvents": {"totalCount": 0},
        "labels": {"nodes": [], "pageInfo": {"hasNextPage": false}},
        "projectItems": {
            "nodes": [{
                "id": format!("PVTI_{id}"),
                "updatedAt": "2026-10-01T00:00:00Z",
                "project": board(),
                "fieldValues": {"nodes": [{
                    "name": "Backlog",
                    "field": {"id": "F_status", "name": "Status", "options": status_field()["options"].clone()},
                }], "pageInfo": {"hasNextPage": false}},
            }],
            "pageInfo": {"hasNextPage": false, "endCursor": null},
        },
        "boards": {"nodes": [{"project": {
            "id": "PVT_board",
            "number": 7,
            "fields": {"nodes": [status_field()], "pageInfo": {"hasNextPage": false}},
        }}]},
        "blockedBy": {"nodes": [], "pageInfo": {"hasNextPage": false, "endCursor": null}},
    })
}
