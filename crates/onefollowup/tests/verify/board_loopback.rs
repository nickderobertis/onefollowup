//! GitHub on 127.0.0.1 as one comment pass and one publish to a GitHub Projects board ask of
//! it, served in process: `GET /rate_limit`, and `POST /graphql` answered from a board whose
//! Host and Owning runs text fields project each ticket record's owner — the e2e crate's
//! `loopback_comments` board, included by path. Every response is dated as GitHub dates one,
//! which is what lets a read spell an item's version, and carries the rate-limit headers the
//! governor reads.

use std::io::{BufRead, BufReader, Read as _, Write as _};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use onetaskgraph_github_projects::graphql as documents;
use serde_json::{Value, json};

use crate::loopback_comments::Ledger;
use crate::loopback_wire::Received;

/// A board served at a loopback GitHub.
pub struct BoardGitHub {
    pub port: u16,
    ledger: Arc<Mutex<Ledger>>,
    refusing: Arc<AtomicBool>,
}

impl BoardGitHub {
    /// Serve `ledger`'s board until the test ends.
    pub fn serving(ledger: Ledger) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        let port = listener.local_addr().expect("its address").port();
        let ledger = Arc::new(Mutex::new(ledger));
        let serving = Arc::clone(&ledger);
        let refusing = Arc::new(AtomicBool::new(false));
        let refused = Arc::clone(&refusing);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                let serving = Arc::clone(&serving);
                let refused = Arc::clone(&refused);
                std::thread::spawn(move || serve(stream, &serving, &refused));
            }
        });
        Self {
            port,
            ledger,
            refusing,
        }
    }

    /// Refuse every GraphQL request with HTTP 403 from now on, as GitHub does a token that may
    /// not read the board, or answer them again.
    pub fn refuse(&self, refusing: bool) {
        self.refusing.store(refusing, Ordering::SeqCst);
    }

    pub fn endpoint(&self) -> String {
        format!("http://127.0.0.1:{}/graphql", self.port)
    }

    /// The board as it stands.
    pub fn ledger(&self) -> Ledger {
        self.ledger.lock().expect("the board").clone()
    }

    /// Change the board as a person or the index would, answering what `change` answers.
    pub fn edit_ledger<R>(&self, change: impl FnOnce(&mut Ledger) -> R) -> R {
        change(&mut self.ledger.lock().expect("the board"))
    }

    /// Post `text` as a comment on the issue `issue` through the GraphQL endpoint, as the
    /// answering agent posts a reply through GitHub: answers the comment's id.
    pub fn post(&self, issue: &str, text: &str) -> String {
        let request = json!({
            "query": "mutation($input:AddCommentInput!){addComment(input:$input){commentEdge{node{id url}}}}",
            "variables": {"input": {"subjectId": issue, "body": text}},
        })
        .to_string();
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).expect("the loopback");
        write!(
            stream,
            "POST /graphql HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{request}",
            request.len()
        )
        .expect("the request is sent");
        stream.shutdown(Shutdown::Write).expect("the request ends");
        let mut reader = BufReader::new(stream);
        let length = headers(&mut reader).expect("an answer").1;
        let mut body = vec![0; length];
        reader.read_exact(&mut body).expect("its body");
        let payload: Value = serde_json::from_slice(&body).expect("JSON");
        payload["data"]["addComment"]["commentEdge"]["node"]["id"]
            .as_str()
            .unwrap_or_else(|| panic!("a reply was added: {payload}"))
            .to_owned()
    }
}

/// One request's first line and its `Content-Length`, or `None` once the client is gone.
fn headers(reader: &mut impl BufRead) -> Option<(String, usize)> {
    let mut line = String::new();
    if reader.read_line(&mut line).ok()? == 0 {
        return None;
    }
    let mut length = 0;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).ok()? == 0 {
            return None;
        }
        if header == "\r\n" {
            return Some((line, length));
        }
        if let Some(value) = header.to_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().unwrap_or(0);
        }
    }
}

fn serve(stream: TcpStream, ledger: &Mutex<Ledger>, refusing: &AtomicBool) {
    let mut writer = stream.try_clone().expect("a stream");
    let mut reader = BufReader::new(stream);
    let reset = chrono::Utc::now().timestamp() + 3600;
    while let Some((line, length)) = headers(&mut reader) {
        let mut body = vec![0; length];
        if reader.read_exact(&mut body).is_err() {
            return;
        }
        let mut status = "200 OK";
        let answer = if line.starts_with("GET /rate_limit") {
            json!({"resources": {
                "graphql": {"limit": 5000, "used": 0, "remaining": 5000, "reset": reset},
                "core": {"limit": 5000, "used": 0, "remaining": 5000, "reset": reset},
            }})
        } else if refusing.load(Ordering::SeqCst) {
            status = "403 Forbidden";
            json!({"message": "Resource not accessible by personal access token"})
        } else {
            let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let received = Received {
                document: request["query"].as_str().unwrap_or_default().to_owned(),
                variables: request["variables"].clone(),
            };
            let mut answer = ledger
                .lock()
                .expect("the board")
                .answer(&received, chrono::Utc::now())
                .answer;
            // What GitHub says the request cost, where the document asks.
            if documents::without_reported_cost(&received.document).is_some() {
                documents::answer_reported_cost(&mut answer["data"], 1);
            }
            answer
        };
        let text = answer.to_string();
        if write!(
            writer,
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nDate: {}\r\nx-ratelimit-limit: 5000\r\nx-ratelimit-remaining: 5000\r\nx-ratelimit-used: 0\r\nx-ratelimit-reset: {reset}\r\nx-ratelimit-resource: graphql\r\nContent-Length: {}\r\n\r\n{text}",
            chrono::Utc::now().format("%a, %d %b %Y %H:%M:%S GMT"),
            text.len()
        )
        .is_err()
        {
            return;
        }
    }
}
