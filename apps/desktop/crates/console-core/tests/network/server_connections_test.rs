use std::time::{Duration, Instant};

use console_core::connections::{FailureKind, classify_failure, status_after_failure};
use console_core::{ServerConnections, ServerStatus};

#[tokio::test]
async fn unchanged_address_keeps_the_same_client() {
    let connections = ServerConnections::new();
    let first = connections.upsert("a", "http://127.0.0.1:1", None).await;
    let second = connections.upsert("a", "http://127.0.0.1:1", None).await;
    assert_eq!(first.base_url().await, second.base_url().await);
    assert_eq!(connections.url("a").as_deref(), Some("http://127.0.0.1:1"));
}

#[tokio::test]
async fn changing_one_server_leaves_another_and_old_clones_alone() {
    let connections = ServerConnections::new();
    let a_old = connections.upsert("a", "http://127.0.0.1:1", None).await;
    let b = connections.upsert("b", "http://127.0.0.1:2", None).await;

    // The regression: repointing used to move every clone with it.
    let a_new = connections.upsert("a", "http://127.0.0.1:3", None).await;

    assert_eq!(a_old.base_url().await, "http://127.0.0.1:1");
    assert_eq!(a_new.base_url().await, "http://127.0.0.1:3");
    assert_eq!(b.base_url().await, "http://127.0.0.1:2");
    assert_eq!(
        connections.get("a").expect("a").base_url().await,
        "http://127.0.0.1:3"
    );
}

#[tokio::test]
async fn tokens_are_kept_per_server() {
    let connections = ServerConnections::new();
    let a = connections
        .upsert("a", "http://127.0.0.1:1", Some("token-a".into()))
        .await;
    let b = connections
        .upsert("b", "http://127.0.0.1:2", Some("token-b".into()))
        .await;
    assert_eq!(a.transport().auth_token().await.as_deref(), Some("token-a"));
    assert_eq!(b.transport().auth_token().await.as_deref(), Some("token-b"));

    let a_next = connections
        .upsert("a", "http://127.0.0.1:1", Some("token-a2".into()))
        .await;
    assert_eq!(
        a_next.transport().auth_token().await.as_deref(),
        Some("token-a2")
    );
    assert_eq!(b.transport().auth_token().await.as_deref(), Some("token-b"));
}

#[tokio::test]
async fn a_new_token_keeps_what_was_known_about_reachability() {
    let connections = ServerConnections::new();
    connections.upsert("a", "http://127.0.0.1:1", None).await;
    connections.set_status("a", ServerStatus::Online);

    connections
        .upsert("a", "http://127.0.0.1:1", Some("t".into()))
        .await;
    assert_eq!(connections.status("a"), ServerStatus::Online);

    connections.upsert("a", "http://127.0.0.1:9", None).await;
    assert_eq!(connections.status("a"), ServerStatus::Unknown);
}

#[tokio::test]
async fn removed_servers_are_gone() {
    let connections = ServerConnections::new();
    connections.upsert("a", "http://127.0.0.1:1", None).await;
    connections.remove("a");
    assert!(connections.get("a").is_none());
    assert_eq!(connections.status("a"), ServerStatus::Unknown);
}

#[tokio::test]
async fn unreachable_server_is_marked_offline_quickly() {
    // Bind then drop, so the port is closed and the connection is refused.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    drop(listener);

    let connections = ServerConnections::new();
    connections
        .upsert("dead", &format!("http://127.0.0.1:{port}"), None)
        .await;

    let started = Instant::now();
    let status = connections.probe("dead", Duration::from_secs(6)).await;
    assert_eq!(status, ServerStatus::Offline);
    assert_eq!(connections.status("dead"), ServerStatus::Offline);
    assert!(started.elapsed() < Duration::from_secs(6));
}

#[tokio::test]
async fn a_401_marks_the_server_unauthorized_not_offline() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let port = listener.local_addr().expect("addr").port();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut buffer = [0u8; 1024];
                let _ = stream.read(&mut buffer).await;
                let _ = stream
                    .write_all(
                        b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    )
                    .await;
            });
        }
    });

    let connections = ServerConnections::new();
    connections
        .upsert(
            "paired-elsewhere",
            &format!("http://127.0.0.1:{port}"),
            None,
        )
        .await;
    // probe_backend counts a 401 as "the server is there".
    let status = connections
        .probe("paired-elsewhere", Duration::from_secs(6))
        .await;
    assert_eq!(status, ServerStatus::Online);

    let session_error = connections
        .get("paired-elsewhere")
        .expect("client")
        .sessions
        .list(None, None)
        .await
        .expect_err("a 401 must fail the call");
    connections.note_failure("paired-elsewhere", &session_error);
    assert_eq!(
        connections.status("paired-elsewhere"),
        ServerStatus::Unauthorized
    );
}

#[tokio::test]
async fn an_api_error_body_keeps_the_servers_own_message() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let port = listener.local_addr().expect("addr").port();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut buffer = [0u8; 1024];
                let _ = stream.read(&mut buffer).await;
                let body = br#"{"success":false,"error":"Authentication required."}"#;
                let head = format!(
                    "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes()).await;
                let _ = stream.write_all(body).await;
            });
        }
    });

    let connections = ServerConnections::new();
    let client = connections
        .upsert("a", &format!("http://127.0.0.1:{port}"), None)
        .await;
    let error = client
        .sessions
        .list(None, None)
        .await
        .expect_err("must fail");
    assert!(
        format!("{error:#}").contains("Authentication required."),
        "the server's own message must survive: {error:#}"
    );
    // Its text still sorts it as unpaired.
    assert_eq!(classify_failure(&error), FailureKind::Unauthorized);
}

#[test]
fn failures_are_sorted_by_what_the_caller_can_do() {
    assert_eq!(
        classify_failure(&anyhow::anyhow!(
            "Could not reach the server. Is it running?"
        )),
        FailureKind::Unreachable
    );
    assert_eq!(
        classify_failure(&anyhow::anyhow!("Authentication required.")),
        FailureKind::Unauthorized
    );
    assert_eq!(
        classify_failure(&anyhow::anyhow!("Failed to parse sessions response")),
        FailureKind::Other
    );
    assert_eq!(
        status_after_failure(FailureKind::Unreachable),
        Some(ServerStatus::Offline)
    );
    assert_eq!(status_after_failure(FailureKind::Other), None);
    assert_eq!(status_after_failure(FailureKind::Server), None);
}
