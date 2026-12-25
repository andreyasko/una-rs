use std::sync::atomic::AtomicUsize;

use axum::extract::ws::{Message, WebSocketUpgrade};
use axum::routing::{any, get, post};
use futures::{SinkExt as _, StreamExt as _};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use super::*;

const SHORT: Duration = Duration::from_millis(300);
/// Long enough that only a hang takes it.
const PATIENCE: Duration = Duration::from_secs(10);

const LIMITS: Limits = Limits {
    connections: 0,
    headers: None,
    idle: None,
    drain: PATIENCE,
    refused: || {},
};

struct Server {
    addr: SocketAddr,
    shutdown: CancellationToken,
    done: JoinHandle<()>,
}

impl Server {
    async fn start(limits: Limits) -> Self {
        let app = Router::new()
            .route("/", get(|| async { "here" }))
            .route(
                "/peer",
                get(|ConnectInfo(peer): ConnectInfo<SocketAddr>| async move { peer.to_string() }),
            )
            .route(
                "/slow",
                get(|| async {
                    sleep(SHORT * 4).await;
                    "at last"
                }),
            )
            .route("/echo", post(|body: String| async move { body }))
            .route(
                "/ws",
                any(|upgrade: WebSocketUpgrade| async {
                    upgrade.on_upgrade(|mut socket| async move {
                        while let Some(Ok(message)) = socket.recv().await {
                            if matches!(message, Message::Text(_)) {
                                socket.send(message).await.unwrap();
                            }
                        }
                    })
                }),
            );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let shutdown = CancellationToken::new();
        let done = tokio::spawn(serve(listener, app, limits, shutdown.clone()));
        Self {
            addr,
            shutdown,
            done,
        }
    }

    async fn connect(&self) -> TcpStream {
        TcpStream::connect(self.addr).await.unwrap()
    }

    /// Stops the server and says how long it took.
    async fn stop(self) -> Duration {
        let asked = Instant::now();
        self.shutdown.cancel();
        timeout(PATIENCE, self.done)
            .await
            .expect("the server stops")
            .unwrap();
        asked.elapsed()
    }
}

async fn send(stream: &mut TcpStream, text: &str) {
    stream.write_all(text.as_bytes()).await.unwrap();
}

/// All that comes until the server closes; empty when it says nothing.
async fn until_closed(stream: &mut TcpStream) -> String {
    let mut read = Vec::new();
    let closed = timeout(PATIENCE, stream.read_to_end(&mut read)).await;
    // A connection closed with what it sent unread is reset: as closed.
    let _ = closed.expect("the server closes the connection");
    String::from_utf8_lossy(&read).into_owned()
}

/// One answer, up to its body's last bytes `end`.
async fn answer(stream: &mut TcpStream, end: &str) -> String {
    let mut read = Vec::new();
    let mut buf = [0; 1024];
    let whole = async {
        while !read.ends_with(end.as_bytes()) {
            let n = stream.read(&mut buf).await.unwrap();
            assert!(n > 0, "closed after {}", String::from_utf8_lossy(&read));
            read.extend_from_slice(&buf[..n]);
        }
    };
    timeout(PATIENCE, whole).await.expect("an answer");
    String::from_utf8_lossy(&read).into_owned()
}

async fn is_open(stream: &mut TcpStream) -> bool {
    let mut byte = [0];
    timeout(SHORT, stream.read(&mut byte)).await.is_err()
}

const GET: &str = "GET / HTTP/1.1\r\nhost: una\r\n\r\n";

#[tokio::test]
async fn a_connection_that_sends_no_whole_request_is_closed() {
    let server = Server::start(Limits {
        headers: Some(SHORT),
        ..LIMITS
    })
    .await;
    // Nothing; the start of a word HTTP/2 begins with too; half a head.
    for start in [
        "",
        "P",
        "PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n",
        "GET / HTTP/1.1\r\nhost: ",
    ] {
        let mut stream = server.connect().await;
        let since = Instant::now();
        send(&mut stream, start).await;
        let said = until_closed(&mut stream).await;
        assert!(!said.contains("here"), "{start:?}: {said}");
        assert!(since.elapsed() >= SHORT / 2, "{start:?}");
    }
}

#[tokio::test]
async fn headers_sent_a_byte_at_a_time_dont_buy_time() {
    let server = Server::start(Limits {
        headers: Some(SHORT),
        ..LIMITS
    })
    .await;
    let mut stream = server.connect().await;
    let since = Instant::now();
    // A head that could go on for ever, each byte of it as it should be.
    send(&mut stream, "GET / HTTP/1.1\r\nx: ").await;
    let (mut read, mut write) = stream.split();
    let trickle = async {
        while write.write_all(b"a").await.is_ok() {
            sleep(SHORT / 10).await;
        }
        pending::<()>().await;
    };
    let mut said = Vec::new();
    tokio::select! {
        // One that is closed with what it sent unread is reset.
        _ = read.read_to_end(&mut said) => {}
        () = trickle => {}
        () = sleep(PATIENCE) => panic!("the server closes the connection"),
    }
    assert_eq!(String::from_utf8_lossy(&said), "");
    let took = since.elapsed();
    assert!(took >= SHORT / 2 && took < SHORT * 5, "{took:?}");
}

#[tokio::test]
async fn a_connection_kept_open_answers_again_until_it_has_been_idle() {
    let server = Server::start(Limits {
        headers: Some(SHORT),
        idle: Some(SHORT * 5),
        ..LIMITS
    })
    .await;
    let mut stream = server.connect().await;
    // A pause longer than a new connection gets, as a proxy's pool makes.
    for _ in 0..3 {
        send(&mut stream, GET).await;
        assert!(
            answer(&mut stream, "here")
                .await
                .starts_with("HTTP/1.1 200")
        );
        sleep(SHORT * 2).await;
    }
    let since = Instant::now();
    assert_eq!(until_closed(&mut stream).await, "");
    assert!(since.elapsed() >= SHORT);
}

#[tokio::test]
async fn an_answer_may_take_longer_than_the_headers() {
    let server = Server::start(Limits {
        headers: Some(SHORT),
        idle: Some(SHORT),
        ..LIMITS
    })
    .await;
    let mut slow = server.connect().await;
    send(&mut slow, "GET /slow HTTP/1.1\r\nhost: una\r\n\r\n").await;
    answer(&mut slow, "at last").await;

    let mut upload = server.connect().await;
    send(
        &mut upload,
        "POST /echo HTTP/1.1\r\nhost: una\r\ncontent-length: 8\r\n\r\nhalf",
    )
    .await;
    sleep(SHORT * 3).await;
    send(&mut upload, "tail").await;
    answer(&mut upload, "halftail").await;
}

#[tokio::test]
async fn one_connection_more_is_closed_at_once() {
    static REFUSED: AtomicUsize = AtomicUsize::new(0);
    let server = Server::start(Limits {
        connections: 1,
        refused: || {
            REFUSED.fetch_add(1, Ordering::SeqCst);
        },
        ..LIMITS
    })
    .await;
    let mut held = server.connect().await;
    send(&mut held, GET).await;
    answer(&mut held, "here").await;

    let mut more = server.connect().await;
    assert_eq!(until_closed(&mut more).await, "");
    assert_eq!(REFUSED.load(Ordering::SeqCst), 1);

    // The one held isn't disturbed, and its place is free once it is gone.
    send(&mut held, GET).await;
    answer(&mut held, "here").await;
    drop(held);
    let again = async {
        loop {
            let mut stream = server.connect().await;
            let _ = stream.write_all(GET.as_bytes()).await;
            let mut buf = [0; 1024];
            if matches!(stream.read(&mut buf).await, Ok(n) if n > 0) {
                return;
            }
            sleep(Duration::from_millis(10)).await;
        }
    };
    timeout(PATIENCE, again).await.expect("a place");
}

#[tokio::test]
async fn an_open_websocket_holds_no_place_and_has_no_deadline() {
    let server = Server::start(Limits {
        connections: 1,
        headers: Some(SHORT),
        idle: Some(SHORT),
        ..LIMITS
    })
    .await;
    let url = format!("ws://{}/ws", server.addr);
    let (mut socket, _) = tokio_tungstenite::connect_async(url).await.unwrap();
    sleep(SHORT * 3).await;

    let mut stream = server.connect().await;
    send(&mut stream, GET).await;
    answer(&mut stream, "here").await;

    let hello = tokio_tungstenite::tungstenite::Message::text("hello");
    socket.send(hello.clone()).await.unwrap();
    let echoed = timeout(PATIENCE, socket.next()).await.unwrap();
    assert_eq!(echoed.unwrap().unwrap(), hello);
    // Nor does it keep the server from stopping: the module that holds the
    // sockets closes them.
    assert!(server.stop().await < PATIENCE);
}

#[tokio::test]
async fn a_handler_sees_who_connected() {
    let server = Server::start(LIMITS).await;
    let mut stream = server.connect().await;
    let me = stream.local_addr().unwrap().to_string();
    send(&mut stream, "GET /peer HTTP/1.1\r\nhost: una\r\n\r\n").await;
    answer(&mut stream, &me).await;
}

/// Over HTTP/2 without TLS, as a proxy may speak it.
async fn get_h2(client: &reqwest::Client, server: &Server, path: &str) -> String {
    let url = format!("http://{}{path}", server.addr);
    let answer = una_kernel::outbound::send(client.get(url)).await.unwrap();
    assert_eq!(answer.version(), reqwest::Version::HTTP_2);
    answer.text().await.unwrap()
}

#[tokio::test]
async fn an_http2_connection_answers_again_until_it_has_been_idle() {
    let server = Server::start(Limits {
        headers: Some(SHORT),
        idle: Some(SHORT * 2),
        ..LIMITS
    })
    .await;
    let client = reqwest::Client::builder()
        .http2_prior_knowledge()
        .build()
        .unwrap();
    // The port says which connection it is.
    let first = get_h2(&client, &server, "/peer").await;
    // An answer may take longer than a connection may be idle.
    assert_eq!(get_h2(&client, &server, "/slow").await, "at last");
    sleep(SHORT).await;
    assert_eq!(get_h2(&client, &server, "/peer").await, first);
    // The client answers pings all along: being alive isn't asking.
    sleep(SHORT * 5).await;
    assert_ne!(get_h2(&client, &server, "/peer").await, first);
}

/// One that takes no notice of being told to go holds its place no longer.
#[tokio::test]
async fn an_http2_connection_told_to_go_is_cut() {
    let server = Server::start(Limits {
        idle: Some(SHORT),
        ..LIMITS
    })
    .await;
    let mut stream = server.connect().await;
    // The preface and empty settings, then GET / as indexed header fields:
    // the method, the scheme, the path. Nothing it is told is answered.
    stream
        .write_all(b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n\0\0\0\x04\0\0\0\0\0")
        .await
        .unwrap();
    stream
        .write_all(b"\0\0\x03\x01\x05\0\0\0\x01\x82\x86\x84")
        .await
        .unwrap();
    assert!(until_closed(&mut stream).await.contains("here"));
}

#[tokio::test]
async fn stopping_answers_what_was_asked_and_closes_the_rest() {
    let server = Server::start(LIMITS).await;
    let mut silent = server.connect().await;
    let mut idle = server.connect().await;
    send(&mut idle, GET).await;
    answer(&mut idle, "here").await;
    let mut asked = server.connect().await;
    send(&mut asked, "GET /slow HTTP/1.1\r\nhost: una\r\n\r\n").await;
    sleep(SHORT).await;

    let addr = server.addr;
    let (took, answered) = tokio::join!(server.stop(), until_closed(&mut asked));
    assert!(answered.ends_with("at last"), "{answered}");
    assert!(took >= SHORT, "stopped before answering");
    assert_eq!(until_closed(&mut silent).await, "");
    assert_eq!(until_closed(&mut idle).await, "");
    assert!(TcpStream::connect(addr).await.is_err());
}

#[tokio::test]
async fn stopping_doesnt_wait_for_headers_that_dont_come() {
    let server = Server::start(Limits {
        drain: SHORT,
        ..LIMITS
    })
    .await;
    let mut half = server.connect().await;
    send(&mut half, "GET / HTTP/1.1\r\nhost: ").await;
    assert!(is_open(&mut half).await);
    let took = server.stop().await;
    assert!(took >= SHORT && took < PATIENCE, "{took:?}");
    assert_eq!(until_closed(&mut half).await, "");
}
