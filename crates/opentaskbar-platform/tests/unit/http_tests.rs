use super::*;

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
