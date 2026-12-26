//! song_url.js → /song/url（获取播放地址，v5/url，encryptKey）。
//! 与 song_url_new.js（/song/url/new）不同：走 trackercdn v5/url。

use crate::device::DeviceConfig;
use crate::identity::Platform;
use crate::modules::quality::{infer_single, quality_type_id};
use crate::modules::{c_str, q_cookie, q_num, q_str, Ctx};
use crate::request::{ModuleResponse, RequestOptions};
use serde_json::{json, Value};

/// 上游 song_url.js 的流身份参数：(pid, page_id)。
pub fn stream_identity_defaults(identity: Platform) -> (i64, i64) {
    match identity {
        Platform::Lite => (411, 967177915),
        Platform::Standard => (2, 151369488),
    }
}

/// `/v5/url` 的 `version`/`clientver`：Player 22.0.0 `UrlRequestor` 中 `version` 直接等于
/// `SystemUtils.A4`（即 `clientver`），因此标准版使用身份自身的 `clientver`（20489），
/// 不再硬编码上游 JS 的 `11430`；概念版保持 `11430` 不变。
pub fn stream_clientver(identity: Platform) -> i64 {
    match identity {
        Platform::Lite => 11430,
        Platform::Standard => identity.clientver_num(),
    }
}

pub fn handle(q: &Value, ctx: &Ctx) -> Result<ModuleResponse, ModuleResponse> {
    let quality = q_str(q, "quality", "128");
    let opts = build_song_url_options(q, ctx);
    let mut res = ctx.send(&opts)?;
    apply_song_url_response(&mut res, &quality);
    Ok(res)
}

/// 显式布尔开关：只接受 `true` / `1` / `"1"` / `"true"`，避免字符串 `"0"` 被 JS truthy 误判为开启。
fn enabled_flag(q: &Value, key: &str) -> bool {
    match q.get(key) {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64().map(|v| v != 0).unwrap_or(false),
        Some(Value::String(s)) => matches!(s.trim().to_ascii_lowercase().as_str(), "1" | "true"),
        _ => false,
    }
}

/// 构造 `/v5/url`（trackercdn）请求参数，独立抽出便于单元测试与本地 HTTP 验签/验参。
///
/// 参数层对齐 Player V22 `UrlRequestor`：
/// - `quality` 原样透传字符串（含 `viper_hifi`、`viper_atmos3`、`viper_tape` 以及省流变体 `viper_clear2`）；
/// - `usable_quality`（数值 `type_id`）与 `quality_demotion="1"` 为**可选 opt-in** 参数，
///   默认不发送，保持既有调用行为不变。
pub fn build_song_url_options(q: &Value, ctx: &Ctx) -> RequestOptions {
    let identity = ctx.identity;
    let hash = q_str(q, "hash", "").to_ascii_lowercase();
    // 不再注入收藏页 ppage_id 默认值：历史上它被用来尝试解锁已收藏的无版权
    // 歌曲，属于无 VIP 权益旁路。只有调用方明确传入时才透传。
    let ppage_id = q_str(q, "ppage_id", "");
    // JS `params.quality || 128` 保留字符串（'128'/'320'/'flac'/'high'/'viper_hifi'/'viper_clear2'）。
    // 不能用 q_num：'flac'/'high' 解析失败会回落 128，导致始终最低音质。
    let quality = q_str(q, "quality", "128");

    let dev = DeviceConfig::instance();
    let dev_info = dev.get_device_info();

    // 设备信息优先，其次 params/cookie，最后 '-'
    let dfid = {
        let d = dev_info.get("dfid").and_then(|v| v.as_str()).unwrap_or("-");
        if !d.is_empty() && d != "-" {
            d.to_string()
        } else {
            let p = q_str(q, "dfid", "");
            if !p.is_empty() {
                p
            } else {
                let cv = c_str(q, "dfid");
                if !cv.is_empty() {
                    cv
                } else {
                    "-".to_string()
                }
            }
        }
    };
    let mid = {
        let d = dev_info.get("mid").and_then(|v| v.as_str()).unwrap_or("-");
        if !d.is_empty() && d != "-" {
            d.to_string()
        } else {
            let p = q_str(q, "mid", "");
            if !p.is_empty() {
                p
            } else {
                let cv = c_str(q, "KUGOU_API_MID");
                if !cv.is_empty() {
                    cv
                } else {
                    "-".to_string()
                }
            }
        }
    };
    let uuid = {
        let d = dev_info.get("uuid").and_then(|v| v.as_str()).unwrap_or("-");
        if !d.is_empty() && d != "-" {
            d.to_string()
        } else {
            let p = q_str(q, "uuid", "");
            if !p.is_empty() {
                p
            } else {
                let cv = c_str(q, "uuid");
                if !cv.is_empty() {
                    cv
                } else {
                    "-".to_string()
                }
            }
        }
    };
    let guid = {
        let d = dev_info.get("guid").and_then(|v| v.as_str()).unwrap_or("-");
        if !d.is_empty() && d != "-" {
            d.to_string()
        } else {
            let p = q_str(q, "guid", "");
            if !p.is_empty() {
                p
            } else {
                let cv = c_str(q, "KUGOU_API_GUID");
                if !cv.is_empty() {
                    cv
                } else {
                    "-".to_string()
                }
            }
        }
    };
    let server_dev = {
        let d = dev_info.get("serverDev").and_then(|v| v.as_str()).unwrap_or("-");
        if !d.is_empty() && d != "-" {
            d.to_string()
        } else {
            let cv = c_str(q, "KUGOU_API_DEV");
            if !cv.is_empty() {
                cv
            } else {
                "-".to_string()
            }
        }
    };
    let mac = {
        let d = dev_info.get("mac").and_then(|v| v.as_str()).unwrap_or("-");
        if !d.is_empty() && d != "-" {
            d.to_string()
        } else {
            let cv = c_str(q, "KUGOU_API_MAC");
            if !cv.is_empty() {
                cv
            } else {
                "-".to_string()
            }
        }
    };

    // 标准版上游 song_url.js 使用 pid=2 / page_id=151369488；
    // 概念版（lite）使用 pid=411 / page_id=967177915。
    // `ppage_id` 仍然只在调用方显式传入时透传，不恢复默认注入（避免权益旁路）。
    let (pid, page_id) = stream_identity_defaults(identity);
    let stream_ver = stream_clientver(identity);
    let mut pm = json!({
        "album_id": q_num(q, "album_id", 0),
        "area_code": 1,
        "hash": hash,
        "ssa_flag": "is_fromtrack",
        "version": stream_ver,
        "page_id": page_id,
        "quality": quality,
        "album_audio_id": q_num(q, "album_audio_id", 0),
        "behavior": "play",
        "pid": pid,
        "cmd": 26,
        "pidversion": 3001,
        "IsFreePart": if q.get("free_part").is_some() { 1 } else { 0 },
        "cdnBackup": 1,
        "module": "",
        "clientver": stream_ver,
    });
    if !ppage_id.is_empty() {
        if let Some(obj) = pm.as_object_mut() {
            obj.insert("ppage_id".to_string(), json!(ppage_id));
        }
    }

    // 官方 `UrlRequestor` 的 `usable_quality` 是数值 type（QualityFeeUtils.q(type, true)）：
    // - 调用方显式传数值/数字字符串 `usable_quality` 时优先使用调用方值；
    // - 传 `usable_quality_auto=1`（或 `"true"`）时按请求 `quality` 自动映射官方 type_id
    //   （如 viper_hifi→53、viper_atmos3→99、viper_tape→30、viper_clear/viper_clear2→33）；
    // - 两者都没传时省略，不改变默认上游请求。
    if let Some(obj) = pm.as_object_mut() {
        let explicit_uq = match q.get("usable_quality") {
            Some(Value::Number(n)) => n.as_i64(),
            Some(Value::String(s)) => s.trim().parse::<i64>().ok(),
            _ => None,
        };
        if let Some(uq) = explicit_uq {
            obj.insert("usable_quality".to_string(), json!(uq));
        } else if enabled_flag(q, "usable_quality_auto") {
            if let Some(tid) = quality_type_id(&quality) {
                obj.insert("usable_quality".to_string(), json!(tid));
            }
        }
        if enabled_flag(q, "quality_demotion") {
            obj.insert("quality_demotion".to_string(), json!("1"));
        }
    }

    // cookie merge: Object.assign({devices...}, params.cookie)
    let mut cookie = q_cookie(q);
    if let Some(m) = cookie.as_object_mut() {
        m.insert("dfid".to_string(), json!(dfid));
        m.insert("KUGOU_API_MID".to_string(), json!(mid));
        m.insert("uuid".to_string(), json!(uuid));
        m.insert("KUGOU_API_GUID".to_string(), json!(guid));
        m.insert("KUGOU_API_DEV".to_string(), json!(server_dev));
        m.insert("KUGOU_API_MAC".to_string(), json!(mac));
    }

    RequestOptions::new("/v5/url")
        .get("/v5/url")
        .params(pm)
        .encrypt_type("android")
        .encrypt_key(true)
        .header("x-router", "trackercdn.kugou.com")
        .cookie(cookie)
        .identity(identity)
}

/// `/v5/url` 响应后处理：把证据推断出的真实音质写回 `data` 层（含 `quality_info` 诊断）。
pub fn apply_song_url_response(res: &mut ModuleResponse, quality: &str) {
    // /v5/url 是按 quality 请求的：上游要么给该音质的链接、要么在 fail_process
    // 里标记 buy（由 Dart 侧拦掉）。链接到手即代表请求音质成立，把 quality 写回
    // data，供 Dart 侧如实标记实际音质。
    if let Some(obj) = res.body.as_mut_json() {
        // 与 Dart 侧 _extractData 的取值层级保持一致：有 data 就打在 data 上，
        // 没有 data 层时 Dart 会用整个响应体，后处理也必须打在同一层，
        // 否则 quality 字段丢失、实际音质被 fromJson 的默认值恒标成 128。
        if obj.get("data").is_some() {
            if let Some(data) = obj.get_mut("data") {
                let mut taken = std::mem::take(data);
                match &mut taken {
                    Value::Object(_) => stamp_quality(&mut taken, &quality),
                    Value::Array(a) => {
                        if let Some(first) = a.first_mut() {
                            stamp_quality(first, &quality);
                        }
                    }
                    _ => {}
                }
                *data = taken;
            }
        } else {
            match obj {
                Value::Object(_) => stamp_quality(obj, &quality),
                Value::Array(a) => {
                    if let Some(first) = a.first_mut() {
                        stamp_quality(first, &quality);
                    }
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        apply_song_url_response, build_song_url_options, stream_clientver, stream_identity_defaults,
    };
    use crate::identity::Platform;
    use crate::modules::Ctx;
    use crate::request::ModuleResponse;
    use serde_json::{json, Value};
    use std::collections::HashMap;

    fn ctx_for(identity: Platform) -> Ctx {
        Ctx { ip: String::new(), body_bytes: None, identity }
    }

    fn query_pairs(url: &str) -> HashMap<String, String> {
        let q = url.split_once('?').map(|(_, s)| s).unwrap_or("");
        q.split('&')
            .filter(|s| !s.is_empty())
            .map(|kv| {
                let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
                (percent_decode(k), percent_decode(v))
            })
            .collect()
    }

    fn percent_decode(s: &str) -> String {
        let bytes = s.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%' && i + 2 < bytes.len() {
                if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                    out.push(v);
                    i += 3;
                    continue;
                }
            }
            out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
            i += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    #[test]
    fn stream_defaults_match_upstream_by_identity() {
        assert_eq!(stream_identity_defaults(Platform::Lite), (411, 967177915));
        assert_eq!(stream_identity_defaults(Platform::Standard), (2, 151369488));
        assert_eq!(stream_clientver(Platform::Lite), 11430);
        assert_eq!(stream_clientver(Platform::Standard), 20489);
    }

    #[test]
    fn viper_options_only_add_opt_in_params() {
        let ctx = ctx_for(Platform::Standard);
        let base = build_song_url_options(&json!({"hash": "ABCDEF", "quality": "viper_hifi"}), &ctx);
        assert_eq!(base.params.get("quality").and_then(Value::as_str), Some("viper_hifi"));
        assert_eq!(base.params.get("cmd").and_then(Value::as_i64), Some(26));
        assert_eq!(base.params.get("clientver").and_then(Value::as_i64), Some(20489));
        assert_eq!(base.params.get("version").and_then(Value::as_i64), Some(20489));
        assert!(base.params.get("usable_quality").is_none());
        assert!(base.params.get("quality_demotion").is_none());

        let auto = build_song_url_options(
            &json!({"hash": "ABCDEF", "quality": "viper_clear2", "usable_quality_auto": "1", "quality_demotion": "1"}),
            &ctx,
        );
        assert_eq!(auto.params.get("quality").and_then(Value::as_str), Some("viper_clear2"));
        assert_eq!(auto.params.get("usable_quality").and_then(Value::as_i64), Some(33));
        assert_eq!(auto.params.get("quality_demotion").and_then(Value::as_str), Some("1"));

        // quality_demotion="0" 不开启；显式 usable_quality 数值优先于 auto
        let explicit = build_song_url_options(
            &json!({"hash": "ABCDEF", "quality": "viper_hifi", "usable_quality": "30", "usable_quality_auto": true, "quality_demotion": "0"}),
            &ctx,
        );
        assert_eq!(explicit.params.get("usable_quality").and_then(Value::as_i64), Some(30));
        assert!(explicit.params.get("quality_demotion").is_none());

        // type_id 映射覆盖新增档位
        for (q, tid) in [("viper_hifi", 53), ("viper_atmos3", 99), ("viper_tape", 30), ("viper_atmos", 9), ("flac", 3)] {
            let o = build_song_url_options(
                &json!({"hash": "ABCDEF", "quality": q, "usable_quality_auto": true}),
                &ctx,
            );
            assert_eq!(o.params.get("usable_quality").and_then(Value::as_i64), Some(tid), "{q}");
        }
    }

    #[test]
    fn song_url_sends_viper_params_over_http_and_stamps_evidence() {
        let server = tiny_http::Server::http(("127.0.0.1", 0)).unwrap();
        let address = server.server_addr().to_ip().unwrap();
        let handle = std::thread::spawn(move || {
            let req = server.recv().expect("local fixture receives request");
            let url = req.url().to_string();
            req.respond(tiny_http::Response::from_data(
                br#"{"status":1,"data":{"url":["https://cdn.example/stream"],"extName":"flac","bitRate":1411000,"quality":"viper_hifi"}}"#.to_vec(),
            ))
            .expect("respond");
            url
        });
        let ctx = ctx_for(Platform::Standard);
        let q = json!({
            "hash": "ABCDEF123456",
            "quality": "viper_hifi",
            "usable_quality_auto": true,
            "quality_demotion": 1,
        });
        let mut opts = build_song_url_options(&q, &ctx);
        opts.base_url = Some(format!("http://{address}"));
        let mut res = ctx.send(&opts).expect("local fixture success");
        apply_song_url_response(&mut res, &q["quality"].as_str().unwrap().to_string());
        assert_eq!(res.status, 200);

        let url = handle.join().unwrap();
        assert_eq!(url.split('?').next().unwrap(), "/v5/url");
        let pairs = query_pairs(&url);
        assert_eq!(pairs.get("quality").map(String::as_str), Some("viper_hifi"));
        assert_eq!(pairs.get("hash").map(String::as_str), Some("abcdef123456"));
        assert_eq!(pairs.get("usable_quality").map(String::as_str), Some("53"));
        assert_eq!(pairs.get("quality_demotion").map(String::as_str), Some("1"));
        assert_eq!(pairs.get("clientver").map(String::as_str), Some("20489"));
        assert_eq!(pairs.get("version").map(String::as_str), Some("20489"));
        assert_eq!(pairs.get("appid").map(String::as_str), Some("1005"));

        let body = res.body.to_json();
        // 上游回显 quality=viper_hifi，但真实响应只有 1411kbps 普通 16bit FLAC 证据，
        // 内核不能盲信回显；requested 精确保留 viper_hifi 而不是回退成 128。
        assert_eq!(body["data"]["quality"], "flac");
        assert_eq!(body["data"]["quality_info"]["requested"], "viper_hifi");
        assert_eq!(body["data"]["quality_info"]["type_id"], 3);
        assert_eq!(body["data"]["quality_info"]["requires_client_dsp"], false);
    }

    #[test]
    fn viper_clear2_request_keeps_exact_requested_in_quality_info() {
        let mut res = ModuleResponse {
            status: 200,
            body: crate::request::BodyValue::Json(json!({
                "status": 1,
                "data": {"url": ["https://cdn.example/c.flac"], "extName": "flac", "bitRate": 1411000}
            })),
            cookie: Vec::new(),
            headers: HashMap::new(),
        };
        apply_song_url_response(&mut res, "viper_clear2");
        let body = res.body.to_json();
        assert_eq!(body["data"]["quality_info"]["requested"], "viper_clear2");
        assert_eq!(body["data"]["quality_info"]["code"], "flac");
    }
}

/// 请求音质不可用时，上游常常**静默**给出一个更低音质的链接（而不是在
/// fail_process 里标 buy）。`/v5/url` 的请求本身带 quality，上游回显的
/// `quality` 字段可能只是请求值，因此这里不信任声明，只用容器与码率证据推断。
/// 证据不足时写 `unknown` 并附 `quality_info`，不再盲信请求值或默认 128。
fn stamp_quality(data: &mut Value, quality: &str) {
    if data.get("url").is_none() {
        return;
    }
    let resolution = infer_single(data, quality, false);
    let actual = resolution.code;
    if let Some(m) = data.as_object_mut() {
        m.insert("quality".to_string(), json!(actual));
        m.insert("quality_info".to_string(), resolution.to_json());
    }
}
