//! song_url_new.js → /song/url/new（获取播放地址）。

use crate::cache::now_epoch_secs;
use crate::crypto::crypto_md5_str;
use crate::identity::Platform;
use crate::modules::quality::QUALITIES;
use crate::modules::{c_str, param_or_cookie_str, q_cookie, q_truthy, q_str, Ctx};
use crate::request::{ModuleResponse, RequestOptions};
use crate::util::random_string;
use serde_json::{json, Map, Value};

pub use crate::modules::quality::{apply_quality, quality_from_bitrate};

/// `/v6/priv_url` 请求体 `tracker_param.key`。
/// 注意：盐固定为 `185672dd...`（上游两版都用该串），随身份变化的是 appid。
pub fn tracker_key(hash_key: &str, mid: &str, userid: i64, identity: Platform) -> String {
    crypto_md5_str(&format!(
        "{}185672dd44712f60bb1736df5a377e82{}{}{}",
        hash_key,
        identity.appid(),
        mid,
        userid
    ))
}

pub fn handle(q: &Value, ctx: &Ctx) -> Result<ModuleResponse, ModuleResponse> {
    let identity = ctx.identity;
    // JS `params.quality || 128`：请求体里没有 quality 字段，这里取出来只用于
    // 从响应的 url 数组中挑出对应档位（见 apply_quality）。
    let quality = q_str(q, "quality", "128");
    let vip_token = param_or_cookie_str(q, "vip_token", "");
    let token = param_or_cookie_str(q, "token", "");
    let clienttime_ms = (now_epoch_secs() * 1000.0) as i64;
    let userid: i64 = param_or_cookie_str(q, "userid", "0").trim().parse().unwrap_or(0);
    let dfid = {
        let p = q_str(q, "dfid", "");
        if !p.is_empty() {
            p
        } else {
            let cv = c_str(q, "dfid");
            if !cv.is_empty() {
                cv
            } else {
                random_string(24)
            }
        }
    };

    // Number(params?.cookie?.vip_type || params?.vipType || 0)
    let cookie_vip_type: i64 = {
        let cv = c_str(q, "vip_type");
        if !cv.is_empty() {
            cv.trim().parse().unwrap_or(0)
        } else {
            q_str(q, "vipType", "0").trim().parse().unwrap_or(0)
        }
    };
    let vip_type = if vip_token.is_empty() {
        cookie_vip_type
    } else if cookie_vip_type != 0 {
        cookie_vip_type
    } else {
        6
    };

    let hash = q.get("hash").map(|v| crate::util::js_string(Some(v)));
    let mid = c_str(q, "KUGOU_API_MID");
    let mid = if mid.is_empty() { "undefined".to_string() } else { mid };
    let hash_key = hash.unwrap_or_else(|| "undefined".to_string());

    let mut resource = Map::new();
    if let Some(v) = q.get("album_audio_id") {
        if !v.is_null() {
            resource.insert("album_audio_id".to_string(), v.clone());
        }
    }
    resource.insert("collect_list_id".to_string(), json!("3"));
    resource.insert("collect_time".to_string(), json!(clienttime_ms));
    if let Some(v) = q.get("hash") {
        if !v.is_null() {
            resource.insert("hash".to_string(), v.clone());
        }
    }
    resource.insert("id".to_string(), json!(0));
    resource.insert("page_id".to_string(), json!(1));
    resource.insert("type".to_string(), json!("audio"));

    let data_map = json!({
        "area_code": "1",
        "behavior": "play",
        "qualities": QUALITIES.to_vec(),
        "resource": Value::Object(resource),
        "token": token,
        "tracker_param": {
            "all_m": 1,
            "auth": "",
            "is_free_part": if q_truthy(q, "free_part") { 1 } else { 0 },
            "key": tracker_key(&hash_key, &mid, userid, identity),
            "module_id": 0,
            "need_climax": 1,
            "need_xcdn": 1,
            "open_time": "",
            "pid": "411",
            "pidversion": "3001",
            "priv_vip_type": "6",
            "viptoken": vip_token,
        },
        "userid": userid.to_string(),
        "vip": vip_type,
    });

    let mut cookie = q_cookie(q);
    if let Some(m) = cookie.as_object_mut() {
        m.insert("dfid".to_string(), json!(dfid.clone()));
    }

    // 标准版按上游 song_url_new.js 走 gateway.kugou.com + x-router: tracker.kugou.com；
    // 概念版保留既有直连 tracker.kugou.com 的已验证路径。
    let mut opts = RequestOptions::new("/v6/priv_url")
        .post("/v6/priv_url")
        .json_body(data_map)
        .encrypt_type("android")
        .cookie(cookie)
        .identity(identity);
    opts = match identity {
        Platform::Lite => opts.base_url("http://tracker.kugou.com"),
        Platform::Standard => opts
            .base_url("http://gateway.kugou.com")
            .header("x-router", "tracker.kugou.com"),
    };
    let mut res = ctx.send(&opts)?;

    if let Some(obj) = res.body.as_mut_json() {
        // 与 Dart 侧 _extractData 的取值层级保持一致：有 data 就打在 data 上，
        // 没有 data 层时 Dart 会用整个响应体，后处理也必须打在同一层。
        if obj.get("data").is_some() {
            if let Some(data) = obj.get_mut("data") {
                let mut taken = std::mem::take(data);
                match &mut taken {
                    Value::Object(_) => apply_quality(&mut taken, &quality),
                    Value::Array(a) => {
                        if let Some(first) = a.first_mut() {
                            apply_quality(first, &quality);
                        }
                    }
                    _ => {}
                }
                *data = taken;
            }
        } else {
            match obj {
                Value::Object(_) => apply_quality(obj, &quality),
                Value::Array(a) => {
                    if let Some(first) = a.first_mut() {
                        apply_quality(first, &quality);
                    }
                }
                _ => {}
            }
        }
    }
    Ok(res)
}

// 音质挑选、真实档位与证据字段统一由 `crate::modules::quality` 实现；
// 这里保留 re-export，兼容既有调用方与测试。

#[cfg(test)]
mod tests {
    use super::tracker_key;
    use crate::identity::Platform;

    #[test]
    fn tracker_key_uses_identity_appid() {
        let lite = tracker_key("abc", "mid1", 42, Platform::Lite);
        let standard = tracker_key("abc", "mid1", 42, Platform::Standard);
        assert_ne!(lite, standard, "标准版 appid=1005 必须参与 key 计算");
        let expected = crate::crypto::crypto_md5_str(&format!(
            "abc185672dd44712f60bb1736df5a377e821005mid142"
        ));
        assert_eq!(standard, expected);
    }
}
