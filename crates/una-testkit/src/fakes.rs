//! A server on this machine that stands in for what the code under test
//! calls out to: it answers what a test stubs, keeps what it was asked, and
//! fails the test that asked for something nobody stubbed.

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use axum::body::{Bytes, to_bytes};
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderName, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::Value;
use tokio::net::TcpListener;
use tokio::sync::Notify;
use tokio::task::JoinHandle;

const FORM: &str = "application/x-www-form-urlencoded";

/// Starts a [`FakeHttp`] on a port of its own.
///
/// ```ignore
/// let shop = una_testkit::fake_http().await;
/// shop.stub(Method::GET, "/v1/items/{id}", Answer::json(json!({ "price": 5 })));
/// // ... the module calls `shop.url("/v1/items/7")` ...
/// let asked = shop.assert_called(Method::GET, "/v1/items/{id}");
/// assert_eq!(asked.header("authorization"), Some("Bearer key"));
/// ```
///
/// The guard against calls into private networks (`una_kernel::outbound`)
/// refuses this address as it does any other here: a test sets the caller's
/// own setting that allows them, as `sign_in.allow_private_networks`.
pub async fn fake_http() -> FakeHttp {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let kept = Kept::default();
    let router = axum::Router::new()
        .fallback(respond)
        .with_state(kept.clone());
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    FakeHttp { base, kept, server }
}

/// A stand-in server, made by [`fake_http`]. It serves for as long as it is
/// held, and dropping it fails the test if it was asked for something
/// nothing was stubbed for, whatever the code under test made of the `501`
/// it got.
pub struct FakeHttp {
    base: String,
    kept: Kept,
    server: JoinHandle<()>,
}

impl FakeHttp {
    /// The server's URL, without a slash at the end.
    pub fn base(&self) -> &str {
        &self.base
    }

    /// The URL of `path` on it.
    pub fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    /// Answers every `method` request for `path` with `answer`.
    ///
    /// In a path `{id}` stands for any one segment and a last `{*rest}` for
    /// everything from there on; the query isn't part of it. Of the stubs
    /// that match a request the newest answers, so a test changes an answer
    /// by stubbing it again.
    #[track_caller]
    pub fn stub(&self, method: Method, path: &str, answer: Answer) {
        self.add(method, path, Answers::Same(answer));
    }

    /// Answers with each of `answers` in turn. A request after the last is
    /// one nothing was stubbed for.
    #[track_caller]
    pub fn stub_each(&self, method: Method, path: &str, answers: impl IntoIterator<Item = Answer>) {
        self.add(method, path, Answers::Each(answers.into_iter().collect()));
    }

    /// Answers with what `answer` makes of the request, for a stand-in that
    /// keeps state. An assertion that fails in it fails the test.
    ///
    /// Don't let it hold this server: neither would ever be dropped, and
    /// what nothing was stubbed for would go unreported.
    #[track_caller]
    pub fn stub_with(
        &self,
        method: Method,
        path: &str,
        answer: impl Fn(&Asked) -> Answer + Send + Sync + 'static,
    ) {
        self.add(method, path, Answers::With(Arc::new(answer)));
    }

    #[track_caller]
    fn add(&self, method: Method, path: &str, answers: Answers) {
        check_pattern(path);
        self.kept.lock().stubs.push(Stub {
            method,
            path: path.to_owned(),
            answers,
        });
    }

    /// Everything asked so far, in the order it came.
    pub fn asked(&self) -> Vec<Asked> {
        self.kept.lock().asked.clone()
    }

    /// The `method` requests for `path` (a pattern, as for [`Self::stub`]),
    /// in the order they came.
    #[track_caller]
    pub fn calls(&self, method: Method, path: &str) -> Vec<Asked> {
        check_pattern(path);
        let mut asked = self.asked();
        asked.retain(|a| a.method == method && captures(path, &a.path).is_some());
        asked
    }

    /// How many `method` requests came for `path`.
    #[track_caller]
    pub fn count(&self, method: Method, path: &str) -> usize {
        self.calls(method, path).len()
    }

    /// Fails unless a `method` request came for `path`; returns the last.
    #[track_caller]
    pub fn assert_called(&self, method: Method, path: &str) -> Asked {
        let last = self.calls(method.clone(), path).pop();
        last.unwrap_or_else(|| panic!("{method} {path} wasn't asked for; {}", self.kept.lock()))
    }

    /// Fails unless exactly `times` `method` requests came for `path`;
    /// returns them.
    #[track_caller]
    pub fn assert_called_times(&self, method: Method, path: &str, times: usize) -> Vec<Asked> {
        let calls = self.calls(method.clone(), path);
        assert!(
            calls.len() == times,
            "{method} {path} was asked for {} times, not {times}; {}",
            calls.len(),
            self.kept.lock()
        );
        calls
    }
}

impl Drop for FakeHttp {
    fn drop(&mut self) {
        self.server.abort();
        let kept = self.kept.lock();
        if kept.faults.is_empty() {
            return;
        }
        let report = format!("{}; {kept}", kept.faults.join("; "));
        drop(kept);
        // A second panic would abort the process, and the first may well
        // come of this.
        if std::thread::panicking() {
            eprintln!("{report}");
        } else {
            panic!("{report}");
        }
    }
}

/// What a [`FakeHttp`] answers a request with.
#[derive(Clone)]
pub struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: Bytes,
    delay: Duration,
    held: Option<Arc<Notify>>,
    dropped: bool,
}

impl Answer {
    /// `status` with no body.
    pub fn empty(status: StatusCode) -> Self {
        Self {
            status,
            headers: HeaderMap::new(),
            body: Bytes::new(),
            delay: Duration::ZERO,
            held: None,
            dropped: false,
        }
    }

    /// A `200` with `body` as JSON.
    pub fn json(body: impl Serialize) -> Self {
        Self::body("application/json", serde_json::to_vec(&body).unwrap())
    }

    /// A `200` with `body` as it is.
    pub fn body(content_type: &str, body: impl Into<Bytes>) -> Self {
        let mut answer = Self::empty(StatusCode::OK).header("content-type", content_type);
        answer.body = body.into();
        answer
    }

    /// No answer: the connection is closed on the caller.
    pub fn dropped() -> Self {
        let mut answer = Self::empty(StatusCode::OK);
        answer.dropped = true;
        answer
    }

    pub fn status(mut self, status: StatusCode) -> Self {
        self.status = status;
        self
    }

    /// Sets a header, in place of one of that name.
    pub fn header(mut self, name: &str, value: &str) -> Self {
        let name: HeaderName = name.parse().unwrap();
        self.headers.insert(name, value.parse().unwrap());
        self
    }

    /// Answers after `delay`.
    pub fn delay(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }

    /// Answers once `let_go` is notified, for a test of what happens while
    /// an answer is on its way.
    pub fn held(mut self, let_go: Arc<Notify>) -> Self {
        self.held = Some(let_go);
        self
    }

    async fn delivered(self) -> Response {
        tokio::time::sleep(self.delay).await;
        if let Some(let_go) = self.held {
            let_go.notified().await;
        }
        if self.dropped {
            // Ends the task that serves the connection, and so closes it
            // before a byte is written. Unlike `panic!`, it prints nothing.
            resume_unwind(Box::new("the connection is dropped"));
        }
        (self.status, self.headers, self.body).into_response()
    }
}

/// A request a [`FakeHttp`] got. Printed, it names its headers and the
/// names in its query, but not their values, which may be secrets.
#[derive(Clone)]
pub struct Asked {
    pub method: Method,
    /// Without the query, as it was sent: what was percent-encoded still is.
    pub path: String,
    pub headers: HeaderMap,
    pub body: Bytes,
    query: Vec<(String, String)>,
    /// The body's fields, if it was sent as a form.
    form: Option<Vec<(String, String)>>,
    /// What the names in the stub's path stood for.
    params: HashMap<String, String>,
}

impl Asked {
    /// Reads a request; the error is a body that broke off.
    async fn read(request: Request) -> Result<Self, String> {
        let (head, body) = request.into_parts();
        let path = head.uri.path().to_owned();
        let body = to_bytes(body, usize::MAX)
            .await
            .map_err(|e| format!("the body of {} {path} broke off: {e}", head.method))?;
        let query = fields(head.uri.query().unwrap_or_default().as_bytes());
        let is_form = head
            .headers
            .get(header::CONTENT_TYPE)
            .is_some_and(|kind| kind.as_bytes().starts_with(FORM.as_bytes()));
        let form = is_form.then(|| fields(&body));
        Ok(Self {
            method: head.method,
            path,
            headers: head.headers,
            body,
            query,
            form,
            params: HashMap::new(),
        })
    }

    /// The value of a header, if it was sent.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(|value| value.to_str().unwrap())
    }

    /// What `{name}` in the stub's path stood for.
    ///
    /// # Panics
    /// When the stub that answered has no such name.
    #[track_caller]
    pub fn param(&self, name: &str) -> &str {
        self.params
            .get(name)
            .unwrap_or_else(|| panic!("no `{{{name}}}` in the path stubbed for {self}"))
    }

    /// The query's fields; the last of those with the same name.
    pub fn query(&self) -> HashMap<String, String> {
        self.query.iter().cloned().collect()
    }

    /// The fields of a form; the last of those with the same name.
    ///
    /// # Panics
    /// When the body wasn't sent as `application/x-www-form-urlencoded`.
    #[track_caller]
    pub fn form(&self) -> HashMap<String, String> {
        let form = self.form.as_ref();
        let form = form.unwrap_or_else(|| panic!("the body isn't a form: {self}"));
        form.iter().cloned().collect()
    }

    /// The body as JSON.
    ///
    /// # Panics
    /// When it isn't.
    #[track_caller]
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|e| panic!("the body isn't JSON ({e}): {self}"))
    }
}

impl fmt::Display for Asked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.method, self.path)?;
        for (i, (name, _)) in self.query.iter().enumerate() {
            write!(f, "{}{name}=…", if i == 0 { '?' } else { '&' })?;
        }
        let kind = self.headers.get(header::CONTENT_TYPE);
        let kind = kind.and_then(|kind| kind.to_str().ok());
        match (self.body.len(), kind) {
            (0, _) => Ok(()),
            (n, Some(kind)) => write!(f, " with {n} bytes of {kind}"),
            (n, None) => write!(f, " with {n} bytes"),
        }
    }
}

impl fmt::Debug for Asked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let headers: Vec<&str> = self.headers.keys().map(HeaderName::as_str).collect();
        write!(f, "{self}, headers {}", headers.join(", "))
    }
}

/// The fields of a query or of a form's body, however long.
fn fields(encoded: &[u8]) -> Vec<(String, String)> {
    form_urlencoded::parse(encoded).into_owned().collect()
}

/// What the server and its handle share. The lock isn't held while an
/// answer is made or sent.
#[derive(Clone, Default)]
struct Kept(Arc<Mutex<Log>>);

impl Kept {
    /// A failed assertion prints the log while it holds the lock, and the
    /// handle is dropped after it: poison says nothing here.
    fn lock(&self) -> MutexGuard<'_, Log> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Default)]
struct Log {
    stubs: Vec<Stub>,
    asked: Vec<Asked>,
    /// What fails the test when the server is dropped.
    faults: Vec<String>,
}

impl Log {
    /// Keeps a request and finds what answers it; the error says why
    /// nothing does.
    fn next(&mut self, asked: &mut Asked) -> Result<Next, String> {
        let found = self.stubs.iter_mut().rev().find_map(|stub| {
            let params = captures(&stub.path, &asked.path)?;
            (stub.method == asked.method).then_some((stub, params))
        });
        let next = match found {
            None => Err(format!("nothing is stubbed for {asked}")),
            Some((stub, params)) => {
                asked.params = params;
                stub.answers
                    .next()
                    .ok_or_else(|| format!("no answer is left for {asked}"))
            }
        };
        self.asked.push(asked.clone());
        next
    }
}

impl fmt::Display for Log {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.asked.is_empty() {
            return f.write_str("the server was asked for nothing");
        }
        f.write_str("the server was asked for")?;
        for asked in &self.asked {
            write!(f, "\n  {asked}")?;
        }
        Ok(())
    }
}

struct Stub {
    method: Method,
    path: String,
    answers: Answers,
}

type Responder = Arc<dyn Fn(&Asked) -> Answer + Send + Sync>;

enum Answers {
    Same(Answer),
    Each(VecDeque<Answer>),
    With(Responder),
}

/// An answer, or what makes it.
enum Next {
    Ready(Answer),
    Made(Responder),
}

impl Answers {
    fn next(&mut self) -> Option<Next> {
        match self {
            Self::Same(answer) => Some(Next::Ready(answer.clone())),
            Self::Each(left) => left.pop_front().map(Next::Ready),
            Self::With(responder) => Some(Next::Made(responder.clone())),
        }
    }
}

/// A pattern that no request can match would let a test that something
/// wasn't asked for pass whatever was.
#[track_caller]
fn check_pattern(path: &str) {
    assert!(
        path.starts_with('/') && !path.contains('?'),
        "a path starts with a slash and has no query: {path}"
    );
}

/// What the names in `pattern` stand for in `path`, if it matches.
fn captures(pattern: &str, path: &str) -> Option<HashMap<String, String>> {
    let mut found = HashMap::new();
    let mut rest = Some(path);
    for segment in pattern.split('/') {
        let left = rest?;
        let name = segment.strip_prefix('{').and_then(|s| s.strip_suffix('}'));
        if let Some(name) = name.and_then(|name| name.strip_prefix('*')) {
            found.insert(name.to_owned(), left.to_owned());
            return Some(found);
        }
        let (this, after) = match left.split_once('/') {
            Some((this, after)) => (this, Some(after)),
            None => (left, None),
        };
        match name {
            Some(name) if !this.is_empty() => {
                found.insert(name.to_owned(), this.to_owned());
            }
            None if this == segment => {}
            _ => return None,
        }
        rest = after;
    }
    rest.is_none().then_some(found)
}

async fn respond(State(kept): State<Kept>, request: Request) -> Response {
    let answer = match Asked::read(request).await {
        Err(fault) => Err(fault),
        Ok(mut asked) => {
            // Its own statement, to let the lock go.
            let next = kept.lock().next(&mut asked);
            next.and_then(|next| make(next, &asked))
        }
    };
    match answer {
        Ok(answer) => answer.delivered().await,
        Err(fault) => {
            kept.lock().faults.push(fault.clone());
            (StatusCode::NOT_IMPLEMENTED, fault).into_response()
        }
    }
}

fn make(next: Next, asked: &Asked) -> Result<Answer, String> {
    match next {
        Next::Ready(answer) => Ok(answer),
        // The panic has printed its message, which may quote a header, so
        // the fault doesn't repeat it.
        Next::Made(responder) => catch_unwind(AssertUnwindSafe(|| responder(asked)))
            .map_err(|_| format!("making the answer to {asked} panicked")),
    }
}
