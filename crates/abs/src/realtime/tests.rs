use super::*;
use crate::{DeviceInfo, Tokens};
use testkit::Deadline;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};
use tokio_tungstenite::{
    WebSocketStream, accept_hdr_async,
    tungstenite::handshake::server::{Request, Response},
};

type Socket = WebSocketStream<TcpStream>;

async fn setup() -> (TcpListener, Client) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = Client::new(&format!("http://{}/books/", listener.local_addr().unwrap()), DeviceInfo::new("test", "0"))
        .unwrap()
        .with_tokens(Tokens::new("SECRET-ACCESS", "SECRET-REFRESH"));
    (listener, client)
}

async fn text(socket: &mut Socket) -> String {
    tokio::time::timeout(Deadline::new().left(), socket.next()).await.unwrap().unwrap().unwrap().into_text().unwrap().to_string()
}

async fn send(socket: &mut Socket, text: &str) {
    socket.send(Message::Text(text.to_owned().into())).await.unwrap();
}

#[allow(clippy::result_large_err, reason = "Tungstenite fixes the handshake callback error type.")]
async fn accept(listener: &TcpListener) -> Socket {
    let (tcp, _) = listener.accept().await.unwrap();
    let mut socket = accept_hdr_async(tcp, |request: &Request, response: Response| {
        assert_eq!(request.uri().to_string(), "/books/socket.io/?EIO=4&transport=websocket");
        assert!(!format!("{request:?}").contains("SECRET"));
        Ok(response)
    })
    .await
    .unwrap();
    send(&mut socket, r#"0{"sid":"test","upgrades":[],"pingInterval":25000,"pingTimeout":20000}"#).await;
    assert_eq!(text(&mut socket).await, "40");
    send(&mut socket, r#"40{"sid":"test"}"#).await;
    assert_eq!(text(&mut socket).await, auth_packet("SECRET-ACCESS"));
    socket
}

async fn next(connection: &mut Connection) -> Result<Event> {
    tokio::time::timeout(Deadline::new().left(), connection.next()).await.unwrap().unwrap()
}

#[tokio::test]
async fn authentication_events_heartbeats_and_commands_use_socket_messages() {
    let (listener, client) = setup().await;
    let server = tokio::spawn(
        async move {
            let mut socket = accept(&listener).await;
            send(&mut socket, r#"42["init",{"userId":"u","usersOnline":[{"id":"u","username":"Jo"}]}]"#).await;
            send(&mut socket, r#"42["future_event",{"extra":true}]"#).await;
            send(&mut socket, r#"42["task_started",{"id":"t","action":"library-scan","data":{"libraryId":"l"},"startedAt":17}]"#).await;
            assert_eq!(text(&mut socket).await, r#"42["cancel_scan","l"]"#);
            assert_eq!(text(&mut socket).await, r#"42["set_log_listener",2]"#);
            assert_eq!(text(&mut socket).await, r#"42["remove_log_listener"]"#);
            send(&mut socket, "2").await;
            assert_eq!(text(&mut socket).await, "3");
        }
        .with_subscriber(tracing::subscriber::NoSubscriber::default()),
    );
    let mut connection = client.realtime();
    assert!(matches!(next(&mut connection).await.unwrap(), Event::Connected(users) if users[0].id == "u"));
    assert!(matches!(next(&mut connection).await.unwrap(), Event::TaskStarted(task) if task.id == "t"));
    let commands = connection.commands();
    commands.send(Command::CancelScan("l".into())).unwrap();
    commands.send(Command::SetLogListener(2)).unwrap();
    commands.send(Command::RemoveLogListener).unwrap();
    tokio::time::timeout(Deadline::new().left(), server).await.unwrap().unwrap();
    drop(connection);
    assert!(matches!(commands.send(Command::CancelScan("l".into())), Err(Error::Unavailable)));
}

#[tokio::test]
async fn token_expiry_refreshes_once_and_reauthenticates_the_same_socket() {
    let (listener, client) = setup().await;
    let server = tokio::spawn(
        async move {
            let mut socket = accept(&listener).await;
            send(&mut socket, r#"42["auth_failed",{"message":"Token expired"}]"#).await;
            let (mut http, _) = listener.accept().await.unwrap();
            let mut bytes = Vec::new();
            loop {
                let mut byte = [0];
                http.read_exact(&mut byte).await.unwrap();
                bytes.push(byte[0]);
                if bytes.ends_with(b"\r\n\r\n") {
                    break;
                }
            }
            let request = String::from_utf8(bytes).unwrap();
            assert!(request.starts_with("POST /books/auth/refresh "));
            assert!(request.to_lowercase().contains("x-refresh-token: secret-refresh"));
            let body = r#"{"user":{"id":"u","type":"admin","accessToken":"SECRET-NEW","refreshToken":"SECRET-ROTATED"}}"#;
            http.write_all(
                format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes(),
            )
            .await
            .unwrap();
            assert_eq!(text(&mut socket).await, auth_packet("SECRET-NEW"));
            send(&mut socket, r#"42["init",{"userId":"u"}]"#).await;
            // Keep the authenticated connection open until its owner drops it.
            let _ = socket.next().await;
        }
        .with_subscriber(tracing::subscriber::NoSubscriber::default()),
    );
    let mut connection = client.realtime();
    assert!(matches!(next(&mut connection).await.unwrap(), Event::Connected(_)));
    assert_eq!(client.tokens().unwrap().refresh(), "SECRET-ROTATED");
    drop(connection);
    tokio::time::timeout(Deadline::new().left(), server).await.unwrap().unwrap();
}

#[tokio::test]
async fn a_dropped_connection_reconnects_and_authenticates_again() {
    let (listener, client) = setup().await;
    let server = tokio::spawn(
        async move {
            let mut first = accept(&listener).await;
            send(&mut first, r#"42["init",{}]"#).await;
            first.close(None).await.unwrap();
            let mut second = accept(&listener).await;
            send(&mut second, r#"42["init",{}]"#).await;
            send(&mut second, r#"42["backup_applied"]"#).await;
            let _ = second.next().await;
        }
        .with_subscriber(tracing::subscriber::NoSubscriber::default()),
    );
    let mut connection = client.realtime();
    assert!(matches!(next(&mut connection).await.unwrap(), Event::Connected(_)));
    assert_eq!(next(&mut connection).await.unwrap(), Event::Disconnected);
    assert!(matches!(next(&mut connection).await, Err(Error::Transport)));
    assert!(matches!(next(&mut connection).await.unwrap(), Event::Connected(_)));
    assert_eq!(next(&mut connection).await.unwrap(), Event::BackupApplied);
    drop(connection);
    tokio::time::timeout(Deadline::new().left(), server).await.unwrap().unwrap();
}

#[tokio::test]
async fn credentials_never_appear_in_live_urls_debug_or_errors() {
    let (_listener, client) = setup().await;
    let connection = client.realtime();
    let shown = format!("{client:?} {connection:?} {:?} {:?} {}", connection.commands(), Error::Transport, client.socket_url());
    assert!(!shown.contains("SECRET"));
    assert!(!shown.contains("token="));
    assert!(event("unrecognized", serde_json::json!({"secret":"SECRET"})).is_none());
    assert!(event("task_started", serde_json::json!({"id":{ "accessToken":"SECRET"}})).is_none());
}

#[tokio::test]
async fn enabling_transport_trace_logs_cannot_print_the_auth_frame() {
    use std::io::Write;
    #[derive(Clone)]
    struct Capture(Arc<std::sync::Mutex<Vec<u8>>>);
    impl Write for Capture {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let _ = tracing_log::LogTracer::init();
    let bytes = Arc::new(std::sync::Mutex::new(Vec::new()));
    let writer = Capture(bytes.clone());
    let subscriber = tracing_subscriber::fmt().with_max_level(tracing::Level::TRACE).without_time().with_writer(move || writer.clone()).finish();
    async {
        let (listener, client) = setup().await;
        let server = tokio::spawn(
            async move {
                let mut socket = accept(&listener).await;
                send(&mut socket, r#"42["init",{}]"#).await;
                let _ = socket.next().await;
            }
            .with_subscriber(tracing::subscriber::NoSubscriber::default()),
        );
        let mut connection = client.realtime();
        assert!(matches!(next(&mut connection).await.unwrap(), Event::Connected(_)));
        drop(connection);
        tokio::time::timeout(Deadline::new().left(), server).await.unwrap().unwrap();
    }
    .with_subscriber(subscriber)
    .await;
    let log = String::from_utf8(bytes.lock().unwrap().clone()).unwrap();
    assert!(!log.contains("SECRET"), "a credential reached the transport logger");
}
