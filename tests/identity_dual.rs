//! 双账号身份选择接口与概念版专属能力门控的本地 HTTP 集成测试（不触网）。

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

fn tcp_request(port: u16, raw: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    stream.write_all(raw.as_bytes()).expect("write request");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    let mut buf = String::new();
    let _ = stream.read_to_string(&mut buf);
    buf
}

fn get(port: u16, path: &str, extra_headers: &str) -> String {
    tcp_request(
        port,
        &format!(
            "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n{extra_headers}Connection: close\r\n\r\n"
        ),
    )
}

#[test]
fn dual_identity_selection_and_concept_gate() {
    let port = kugou_api_core::server::start(
        0,
        std::env::temp_dir()
            .join(format!("kugou_identity_dual_{}", std::process::id()))
            .to_string_lossy()
            .into_owned(),
    )
    .expect("server start");

    // 1) 缺省 lite
    let lite = get(port, "/identity", "");
    assert!(lite.contains("200 OK"), "got: {lite}");
    assert!(lite.contains("\"identity\":\"lite\""), "got: {lite}");
    assert!(lite.contains("\"appid\":\"3116\""), "got: {lite}");

    // 2) query identity=standard
    let standard = get(port, "/identity?identity=standard", "");
    assert!(standard.contains("200 OK"), "got: {standard}");
    assert!(standard.contains("\"identity\":\"standard\""), "got: {standard}");
    assert!(standard.contains("\"appid\":\"1005\""), "got: {standard}");
    assert!(standard.contains("\"clientver\":\"20489\""), "got: {standard}");
    assert!(standard.contains("X-Kugou-Identity: standard"), "got: {standard}");
    assert!(standard.contains("KUGOU_API_PLATFORM=standard"), "got: {standard}");
    assert!(standard.contains("\"concept_only_enabled\":false"), "got: {standard}");
    assert!(standard.contains("\"max_quality_hint\":\"viper_tape\""), "got: {standard}");

    // 3) cookie 选择 standard（同一 URL，验证缓存 key 含身份，不会命中上面的 lite 缓存）
    let by_cookie = get(port, "/identity", "Cookie: KUGOU_API_PLATFORM=standard\r\n");
    assert!(by_cookie.contains("\"identity\":\"standard\""), "got: {by_cookie}");

    // 4) header 选择 standard（且优先于 cookie=lite）
    let by_header = get(
        port,
        "/identity",
        "Cookie: KUGOU_API_PLATFORM=lite\r\nX-Kugou-Platform: standard\r\n",
    );
    assert!(by_header.contains("\"identity\":\"standard\""), "got: {by_header}");

    // 5) 非法 identity → 400
    let bad = get(port, "/identity?identity=unknown", "");
    assert!(bad.contains("400 Bad Request"), "got: {bad}");
    assert!(bad.contains("未知 identity"), "got: {bad}");

    // 6) 标准版会话下概念版专属能力直接 403，不发上游请求
    let gated = get(port, "/youth/day/vip?identity=standard", "");
    assert!(gated.contains("403 Forbidden"), "got: {gated}");
    assert!(gated.contains("概念版(lite)专属"), "got: {gated}");
    assert!(gated.contains("\"capability\":\"youth\""), "got: {gated}");
    assert!(gated.contains("\"identity\":\"standard\""), "got: {gated}");

    let gated_ai = get(port, "/ai/free/config?identity=standard", "");
    assert!(gated_ai.contains("403 Forbidden"), "got: {gated_ai}");
    assert!(gated_ai.contains("\"capability\":\"ai/free\""), "got: {gated_ai}");

    kugou_api_core::server::stop();
}

#[test]
fn user_vip_and_info_routes_registered_without_shadowing() {
    let mut routes: Vec<(&'static str, kugou_api_core::modules::ModuleFn)> = Vec::new();
    kugou_api_core::modules::register(&mut routes);

    let prefix_match = |route: &str, path: &str| -> bool {
        path == route
            || (path.len() > route.len()
                && path.starts_with(route)
                && path.as_bytes().get(route.len()) == Some(&b'/'))
    };
    for path in ["/user/vip/detail", "/user/info"] {
        let first = routes
            .iter()
            .find(|(route, _)| prefix_match(route, path))
            .map(|(route, _)| *route);
        assert_eq!(first, Some(path), "{path} 必须注册且不被其它路由抢先命中");
    }
}
