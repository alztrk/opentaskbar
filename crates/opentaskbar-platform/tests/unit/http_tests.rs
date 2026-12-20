use super::*;

fn test_key(name: &str) -> SessionKey {
    SessionKey {
        agent: format!("OpenTaskbar-test/{name}"),
        proxy: Proxy::Default,
        timeouts: [1_000, 1_000, 1_000, 1_000],
        host: "127.0.0.1".to_owned(),
        port: 9,
    }
}

/// Opens a real WinHTTP session and connection handle. No request is sent.
fn test_connection(key: &SessionKey) -> (*mut core::ffi::c_void, *mut core::ffi::c_void) {
    let mut cfg = HttpCfg::new(&key.agent);
    cfg.proxy = key.proxy;
    cfg.timeouts = key.timeouts;
    cfg.port = key.port;
    open_connection(&cfg, &key.host).expect("WinHTTP session")
}

#[test]
fn an_idle_session_is_reused_for_the_same_key() {
    let pool = SessionPool::new();
    let key = test_key("reuse");
    let (session, connect) = test_connection(&key);
    let now = Instant::now();
    pool.put(key.clone(), session, connect, now);

    let idle = pool
        .take(&key, now + Duration::from_secs(1))
        .expect("idle session reused");
    assert_eq!(idle.session, session);
    assert_eq!(idle.connect, connect);
}

#[test]
fn foreign_or_expired_idle_sessions_are_not_reused() {
    let pool = SessionPool::new();
    let key = test_key("expiry");
    let (session, connect) = test_connection(&key);
    let now = Instant::now();
    pool.put(key.clone(), session, connect, now);

    assert!(pool.take(&test_key("other"), now).is_none());
    assert!(pool.take(&key, now + SESSION_IDLE_TTL).is_none());
}

#[test]
fn idle_sessions_are_capped_per_key_and_close_the_surplus() {
    let pool = SessionPool::new();
    let key = test_key("cap");
    let now = Instant::now();
    for _ in 0..=SESSION_MAX_IDLE_PER_KEY {
        let (session, connect) = test_connection(&key);
        pool.put(key.clone(), session, connect, now);
    }
    let mut taken = 0;
    while pool.take(&key, now).is_some() {
        taken += 1;
    }
    assert_eq!(taken, SESSION_MAX_IDLE_PER_KEY);
}

/// Two sequential requests to one host must ride the same keep-alive
/// connection instead of paying a fresh handshake each time.
#[test]
fn sequential_requests_reuse_one_keep_alive_connection() {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let (accepted_tx, accepted_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut accepted = 0usize;
        let mut served = 0usize;
        'accept: while served < 2 {
            let Ok((stream, _)) = listener.accept() else {
                break;
            };
            accepted += 1;
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut reader = BufReader::new(stream);
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                if line == "\r\n" {
                    let response =
                        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: keep-alive\r\n\r\nok";
                    reader.get_mut().write_all(response).unwrap();
                    served += 1;
                    if served == 2 {
                        break 'accept;
                    }
                }
            }
        }
        let _ = accepted_tx.send(accepted);
    });

    let mut cfg = HttpCfg::new("OpenTaskbar-test/keep-alive");
    cfg.proxy = Proxy::Default;
    cfg.timeouts = [2_000, 2_000, 2_000, 2_000];
    let url = format!("http://127.0.0.1:{port}/ping");
    assert_eq!(get_body(&cfg, &url), Some((200, b"ok".to_vec())));
    assert_eq!(get_body(&cfg, &url), Some((200, b"ok".to_vec())));
    assert_eq!(
        accepted_rx.recv_timeout(Duration::from_secs(5)).unwrap(),
        1,
        "both requests must share one connection"
    );
}

#[test]
fn parse_url_handles_ports_schemes_and_root_resources() {
    assert_eq!(
        parse_url("https://example.com/api/v1?q=1"),
        Some(("example.com".into(), 443, true, "/api/v1?q=1".into()))
    );
    assert_eq!(
        parse_url("https://example.com:8443"),
        Some(("example.com".into(), 8443, true, "/".into()))
    );
    assert_eq!(
        parse_url("http://127.0.0.1:9010/battery"),
        Some(("127.0.0.1".into(), 9010, false, "/battery".into()))
    );
    assert_eq!(parse_url("not-a-url"), None);
    assert_eq!(parse_url("https://"), None);
}

#[test]
fn cfg_keeps_each_caller_policy_explicit() {
    let mut cfg = HttpCfg::new("OpenTaskbar/1.0");
    cfg.timeouts = [2_000, 2_000, 3_000, 4_000];
    cfg.max_response_bytes = Some(256 * 1024);
    assert_eq!(cfg.proxy, Proxy::Automatic);
    assert_eq!(cfg.timeouts[3], 4_000);
    assert_eq!(cfg.max_response_bytes, Some(262_144));
    let mut other = HttpCfg::download();
    other.proxy = Proxy::Default;
    assert_eq!(other.proxy, Proxy::Default);
    assert_eq!(other.port, 443);
}

#[test]
fn request_headers_ask_for_gzip_exactly_once() {
    let default = request_header_text(&HttpCfg::new("OpenTaskbar/1.0"));
    assert_eq!(default.matches("Accept-Encoding").count(), 1);
    assert!(default.contains("Accept-Encoding: gzip"));

    let mut custom = HttpCfg::new("OpenTaskbar/1.0");
    custom
        .headers
        .push(("Accept-Encoding".to_owned(), "identity".to_owned()));
    custom.headers.push(("X-Test".to_owned(), "1".to_owned()));
    let text = request_header_text(&custom);
    assert_eq!(text.matches("Accept-Encoding").count(), 1);
    assert!(text.contains("Accept-Encoding: identity"));
    assert!(text.contains("X-Test: 1"));
}
