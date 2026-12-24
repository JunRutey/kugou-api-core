//! login 系列：酷狗扫码 qr_check / qr_create / qr_key，手机号 cellphone，
//! 登录态 token 刷新，设备管理 device / device_kick / device / qr_authorize。
//! 已移除：微信 openplat/wx 登录、QQ 扫码登录。

use crate::cache::now_epoch_secs;
use crate::crypto::{base64_encode, crypto_aes_decrypt, crypto_aes_encrypt, crypto_rsa_encrypt};
use crate::identity::Platform;
use crate::modules::{
    cookie_or_param_str, c_num, c_str, forward, q_cookie, q_num, q_str, q_truthy, Ctx,
};
use crate::request::{BodyValue, ModuleResponse};
use crate::util::{calculate_mid, random_string};
use serde_json::{json, Map, Value};
use std::collections::HashMap;

const LITE_T2_KEY: &str = "fd14b35e3f81af3817a20ae7adae7020";
const LITE_T2_IV: &str = "17a20ae7adae7020";
const LITE_T1_KEY: &str = "5e4ef500e9597fe004bd09a46d8add98";
const LITE_T1_IV: &str = "04bd09a46d8add98";
/// 标准版 token 续期 p3 的固定 AES key/iv（上游 login_token.js）。
const STANDARD_T3_KEY: &str = "90b8382a1bb4ccdcf063102053fd75b8";
const STANDARD_T3_IV: &str = "f063102053fd75b8";
/// 标准版登录/续期使用的固定 t3 占位值。
const STANDARD_T3_PLACEHOLDER: &str = "MCwwLDAsMCwwLDAsMCwwLDA=";

fn now_ms() -> i64 {
    (now_epoch_secs() * 1000.0) as i64
}

/// AES 密文串（opt_key 给定则为定长 hex；否则生成 tempKey 并返回）。
fn aes_hex(data: &str, opt_key: Option<&str>, opt_iv: Option<&str>) -> (String, Option<String>) {
    crypto_aes_encrypt(data, opt_key, opt_iv)
}

/// JS `cryptoAesEncrypt(str, {key, iv}).str`（无 tempKey）。
fn aes_hex_fixed(data: &str, key: &str, iv: &str) -> String {
    aes_hex(data, Some(key), Some(iv)).0
}

fn lite_t2(data: &str) -> String {
    aes_hex_fixed(data, LITE_T2_KEY, LITE_T2_IV)
}

fn lite_t1(data: &str) -> String {
    aes_hex_fixed(data, LITE_T1_KEY, LITE_T1_IV)
}

fn rsa_pk(data: &Value, identity: Platform) -> String {
    let s = crate::util::json_stringify(data);
    crypto_rsa_encrypt(&s, Some(identity.rsa_public_key())).to_uppercase()
}

/// JS `Object.keys(getToken).forEach(k => cookie.push(\`${k}=${getToken[k]}\`))`。
fn push_cookie_keys(cookies: &mut Vec<String>, obj: &Value) {
    if let Some(m) = obj.as_object() {
        for (k, v) in m {
            let vs = match v {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                Value::Bool(b) => b.to_string(),
                Value::Null => "undefined".to_string(),
                Value::Object(_) | Value::Array(_) => crate::util::json_stringify(v),
            };
            cookies.push(format!("{}={}", k, vs));
        }
    }
}

/// 合并 secu_params 解密结果：object → body.data 合并 + cookie；string → body.data.token + cookie。
fn apply_secu_params(body: &mut Value, cookies: &mut Vec<String>, secu_hex: &str, key: &str) {
    let got = crypto_aes_decrypt(secu_hex, key, None);
    if let Some(data) = body.get_mut("data") {
        match got {
            Value::Object(m) => {
                if let Some(dm) = data.as_object_mut() {
                    for (k, v) in &m {
                        dm.insert(k.clone(), v.clone());
                    }
                }
                push_cookie_keys(cookies, &Value::Object(m));
            }
            ref t => {
                data.as_object_mut().map(|d| {
                    d.insert("token".to_string(), t.clone());
                });
                if let Value::String(s) = t {
                    cookies.push(format!("token={}", s));
                }
            }
        }
    }
}

/// login.js → /login（密码登录）。
pub fn handle_login(q: &Value, ctx: &Ctx) -> Result<ModuleResponse, ModuleResponse> {
    let identity = ctx.identity;
    let date_now = now_ms();
    let pwd = q_str(q, "password", "");
    let encrypt = aes_hex(
        &crate::util::json_stringify(&json!({ "pwd": pwd, "code": "", "clienttime_ms": date_now })),
        None,
        None,
    );
    let key = encrypt.1.unwrap_or_default();
    let mut data_map = json!({
        "plat": 1,
        "support_multi": 1,
        "clienttime_ms": date_now,
        "t1": "562a6f12a6e803453647d16a08f5f0c2ff7eee692cba2ab74cc4c8ab47fc467561a7c6b586ce7dc46a63613b246737c03a1dc8f8d162d8ce1d2c71893d19f1d4b797685a4c6d3d81341cbde65e488c4829a9b4d42ef2df470eb102979fa5adcdd9b4eecfea8b909ff7599abeb49867640f10c3c70fc444effca9d15db44a9a6c907731e2bb0f22cd9b3536380169995693e5f0e2424e3378097d3813186e3fe96bbe7023808a0981b4e2b6135a76faac",
        "t2": "31c4daf4cf480169ccea1cb7d4a209295865a9d2b788510301694db229b87807469ea0d41b4d4b9173c2151da7294aeebfc9738df154bbdf11a4e117bb5dff6a3af8ce5ce333e681c1f29a44038f27567d58992eb81283e080778ac77db1400fdf49b7cf7e26be2e5af4da7830cc3be4",
        "t3": "MCwwLDAsMCwwLDAsMCwwLDA=",
        "username": q.get("username").cloned().unwrap_or(Value::Null),
        "params": encrypt.0,
        "pk": rsa_pk(&json!({ "clienttime_ms": date_now, "key": key }), identity),
    });
    // 标准版登录体与上游 login.js 一致：额外带设备 dev（用于风控关联设备）。
    if identity == Platform::Standard {
        if let Some(obj) = data_map.as_object_mut() {
            obj.insert("dev".to_string(), json!(c_str(q, "KUGOU_API_DEV")));
        }
    }
    let mut res = forward(
        q, ctx, "POST", "/v9/login_by_pwd", None, None, Some(data_map), "android",
        &[("x-router", "login.user.kugou.com")], false, false,
    )?;
    let mut body = res.body.to_json();
    let status_ok = body.get("status").and_then(|v| v.as_i64()) == Some(1)
        || body.get("status").and_then(|v| v.as_f64()) == Some(1.0);
    if status_ok {
        if let Some(secu) = body
            .get("data")
            .and_then(|d| d.get("secu_params"))
            .and_then(|v| v.as_str())
            .map(String::from)
        {
            apply_secu_params(&mut body, &mut res.cookie, &secu, &key);
            let data = body.get("data").cloned().unwrap_or(json!({}));
            res.cookie
                .push(format!("userid={}", crate::modules::or_num(&data, "userid", 0)));
            res.cookie
                .push(format!("vip_type={}", crate::modules::or_num(&data, "vip_type", 0)));
            res.cookie
                .push(format!("vip_token={}", crate::modules::or_str(&data, "vip_token", "")));
        }
    }
    res.body = BodyValue::Json(body);
    Ok(res)
}

/// login_cellphone.js → /login/cellphone（手机验证码登录）。
pub fn handle_cellphone(q: &Value, ctx: &Ctx) -> Result<ModuleResponse, ModuleResponse> {
    let identity = ctx.identity;
    let date_time = now_ms();
    let mobile = q_str(q, "mobile", "");
    let code = q_str(q, "code", "");
    let encrypt = aes_hex(
        &crate::util::json_stringify(&json!({ "mobile": mobile, "code": code })),
        None,
        None,
    );
    let key = encrypt.1.unwrap_or_default();
    let masked_mobile = {
        let chars: Vec<char> = mobile.chars().collect();
        let mut out = String::new();
        if chars.len() > 2 {
            out.push_str(&chars[..2].iter().collect::<String>());
        }
        out.push_str("*****");
        if let Some(c) = chars.get(10) {
            out.push(*c);
        }
        out
    };
    let dfid = {
        let c = c_str(q, "dfid");
        if c.is_empty() {
            random_string(24)
        } else {
            c
        }
    };
    let mut m = Map::new();
    m.insert("plat".into(), json!(1));
    m.insert("support_multi".into(), json!(1));
    if identity == Platform::Lite {
        let t2 = lite_t2(&format!(
            "{}|0f607264fc6318a92b9e13c65db7cd3c|{}|{}|{}",
            c_str(q, "KUGOU_API_GUID"),
            c_str(q, "KUGOU_API_MAC"),
            c_str(q, "KUGOU_API_DEV"),
            date_time
        ));
        let t1 = lite_t1(&format!("|{}", date_time));
        m.insert("t1".into(), json!(t1));
        m.insert("t2".into(), json!(t2));
    } else {
        // 标准版上游 login_cellphone.js：t1/t2 固定为 0，不使用 lite 的 t1/t2 密钥。
        m.insert("t1".into(), json!(0));
        m.insert("t2".into(), json!(0));
    }
    m.insert("clienttime_ms".into(), json!(date_time));
    m.insert("mobile".into(), json!(masked_mobile));
    m.insert(
        "key".into(),
        json!(crate::helper::sign_params_key_for(
            identity,
            &date_time.to_string(),
            "",
            ""
        )),
    );
    m.insert(
        "pk".into(),
        json!(rsa_pk(
            &json!({ "clienttime_ms": date_time, "key": key }),
            identity
        )),
    );
    m.insert("params".into(), json!(encrypt.0));
    if !q_str(q, "userid", "").is_empty() {
        m.insert("userid".into(), json!(q_str(q, "userid", "")));
    }
    if identity == Platform::Lite {
        m.insert("dfid".into(), json!(dfid));
        m.insert("dev".into(), json!(c_str(q, "KUGOU_API_DEV")));
        m.insert("gitversion".into(), json!("5f0b7c4"));
    } else {
        m.insert("t3".into(), json!(STANDARD_T3_PLACEHOLDER));
    }
    // UA 内嵌版本号与本次身份 clientver 保持一致（标准版=20489，lite=11440）。
    let login_ua = format!(
        "Android16-1070-{}-130-0-LOGIN-wifi",
        identity.clientver()
    );
    let mut res = forward(
        q, ctx, "POST", "/v7/login_by_verifycode", Some("https://loginserviceretry.kugou.com"),
        None, Some(Value::Object(m)), "android",
        &[("support-calm", "1"), ("User-Agent", login_ua.as_str())],
        false, false,
    )?;
    let mut body = res.body.to_json();
    let status_ok = body.get("status").and_then(|v| v.as_i64()) == Some(1)
        || body.get("status").and_then(|v| v.as_f64()) == Some(1.0);
    if status_ok {
        if let Some(secu) = body
            .get("data")
            .and_then(|d| d.get("secu_params"))
            .and_then(|v| v.as_str())
            .map(String::from)
        {
            apply_secu_params(&mut body, &mut res.cookie, &secu, &key);
        }
        let data = body.get("data").cloned().unwrap_or(json!({}));
        res.cookie.push(format!(
            "t1={}",
            crate::modules::or_str(&data, "t1", "undefined")
        ));
        res.cookie.push(format!(
            "token={}",
            crate::modules::or_str(&data, "token", "undefined")
        ));
        res.cookie
            .push(format!("userid={}", crate::modules::or_num(&data, "userid", 0)));
        res.cookie
            .push(format!("vip_type={}", crate::modules::or_num(&data, "vip_type", 0)));
        res.cookie
            .push(format!("vip_token={}", crate::modules::or_str(&data, "vip_token", "")));
    }
    res.body = BodyValue::Json(body);
    Ok(res)
}

/// login_device.js → /login/device（设备列表）。
/// 响应顶层追加 `local_device`（本机设备标识，来自 device_info.json），
/// 供客户端把列表项的 mid/dfid 与本机比对以标记「本机」——上游响应不含该信息，
/// Dart 侧自己缓存的 dfid 可能过期，误判会把本机标成可踢设备。
pub fn handle_device(q: &Value, ctx: &Ctx) -> Result<ModuleResponse, ModuleResponse> {
    let identity = ctx.identity;
    let clienttime_ms = now_ms();
    let token = {
        let p = q_str(q, "token", "");
        if !p.is_empty() {
            p
        } else {
            c_str(q, "token")
        }
    };
    let encrypt = aes_hex(
        &crate::util::json_stringify(&json!({ "token": token })),
        None,
        None,
    );
    let key = encrypt.1.unwrap_or_default();
    let userid = {
        let p = q_num(q, "userid", 0);
        if p != 0 {
            p
        } else {
            c_num(q, "userid", 0)
        }
    };
    let data_map = json!({
        "plat": 1,
        "userid": userid,
        "clienttime_ms": clienttime_ms,
        "pk": rsa_pk(&json!({ "clienttime_ms": clienttime_ms, "key": key }), identity),
        "params": encrypt.0,
    });
    let mut res = forward(
        q, ctx, "POST", "/v2/get_dev", Some("https://userinfoservice.kugou.com"),
        None, Some(data_map), "android", &[], false, false,
    )?;
    let mut body = res.body.to_json();
    body["local_device"] = crate::device::DeviceConfig::instance().get_device_info();
    res.body = BodyValue::Json(body);
    Ok(res)
}

/// login_device_kick.js 的上游参数构建（纯函数，便于单测）。
/// 上游契约：token = 'h5' + RSA 无填充('moc.uoguk.59::' + token) hex 大写；
/// 被踢设备的 t_mid/t/t_appid/t_clientver 四元组由调用方从设备列表项（mid/t/appid/ver）
/// 经 query 传入，缺失时回退本机值；签名交由管线按 encrypt_type="web" 补（web 版盐）。
fn build_kick_params(q: &Value, identity: Platform) -> Value {
    let raw_token = {
        let p = q_str(q, "token", "");
        if !p.is_empty() {
            p
        } else {
            c_str(q, "token")
        }
    };
    let token = format!(
        "h5{}",
        crypto_rsa_encrypt(&format!("moc.uoguk.59::{}", raw_token), None).to_uppercase()
    );
    let guid = c_str(q, "KUGOU_API_GUID");
    let mid = {
        let p = q_str(q, "mid", "");
        if !p.is_empty() {
            p
        } else {
            let cm = c_str(q, "KUGOU_API_MID");
            if !cm.is_empty() {
                cm
            } else if !guid.is_empty() {
                calculate_mid(&guid)
            } else {
                String::new()
            }
        }
    };
    let userid = {
        let p = q_num(q, "userid", 0);
        if p != 0 {
            p
        } else {
            c_num(q, "userid", 0)
        }
    };
    let clienttime_ms = now_ms();
    let t_mid = {
        let v = q_str(q, "t_mid", "");
        if v.is_empty() {
            guid.clone()
        } else {
            v
        }
    };
    let t = {
        let v = q_str(q, "t", "");
        if v.is_empty() {
            clienttime_ms.to_string()
        } else {
            v
        }
    };
    let t_appid = {
        let v = q_str(q, "t_appid", "");
        if v.is_empty() {
            "3116".to_string()
        } else {
            v
        }
    };
    let t_clientver = {
        let v = q_str(q, "t_clientver", "");
        if v.is_empty() {
            "10597".to_string()
        } else {
            v
        }
    };
    let mut data_map = Map::new();
    data_map.insert("appid".to_string(), json!(identity.appid_num()));
    data_map.insert("clientver".to_string(), json!(identity.clientver_num()));
    data_map.insert("clienttime".to_string(), json!(clienttime_ms));
    if !mid.is_empty() {
        data_map.insert("mid".to_string(), json!(mid));
    }
    data_map.insert(
        "uuid".to_string(),
        json!(cookie_or_param_str(q, "uuid", "-")),
    );
    data_map.insert(
        "dfid".to_string(),
        json!(cookie_or_param_str(q, "dfid", "-")),
    );
    data_map.insert("plat".to_string(), json!(1));
    data_map.insert("userid".to_string(), json!(userid));
    data_map.insert("token".to_string(), json!(token));
    data_map.insert("srcappid".to_string(), json!(2919));
    data_map.insert("t_mid".to_string(), json!(t_mid));
    data_map.insert("t".to_string(), json!(t));
    data_map.insert("t_appid".to_string(), json!(t_appid));
    data_map.insert("t_clientver".to_string(), json!(t_clientver));
    Value::Object(data_map)
}

/// login_device_kick.js → /login/device/kick（登出选定设备）。
/// 对齐上游 KuGouMusicApi/module/login_device_kick.js：token 用 RSA 无填充加密
/// （'moc.uoguk.59::' 前缀 + 128 字节右补零，hex 大写，'h5' 前缀），web 版签名。
/// （JS 原版引用未定义变量 calculateMid/uuid/dfid/userid/guid，这里按合理语义补齐。）
pub fn handle_device_kick(q: &Value, ctx: &Ctx) -> Result<ModuleResponse, ModuleResponse> {
    let data_map = build_kick_params(q, ctx.identity);
    forward(
        q, ctx, "GET", "/loginservice/v1/dev_logout", None, Some(data_map), None, "web",
        &[("Host", "gateway.kugou.com")], false, false,
    )
}

/// login_qr_check.js → /login/qr/check（二维码状态检查）。
pub fn qr_check_params(q: &Value, identity: Platform) -> Value {
    json!({
        "plat": 4,
        "appid": identity.appid_num(),
        "srcappid": 2919,
        "qrcode": q_str(q, "key", ""),
        // 与上游 Node login_qr_check 对齐：扫码校验必须带设备 dev，
        // 否则签发的 token 在后续 /login/token 续期时可能被判 20018。
        "dev": c_str(q, "KUGOU_API_DEV"),
    })
}

pub fn handle_qr_check(q: &Value, ctx: &Ctx) -> Result<ModuleResponse, ModuleResponse> {
    let identity = ctx.identity;
    let mut res = forward(
        q, ctx, "GET", "/v2/get_userinfo_qrcode", Some("https://login-user.kugou.com"),
        Some(qr_check_params(q, identity)),
        None, "web", &[], false, false,
    )?;
    let mut body = res.body.to_json();
    let status = body
        .get("data")
        .and_then(|d| d.get("status"))
        .and_then(|v| v.as_i64())
        .unwrap_or(-1);
    if status == 4 {
        let data = body.get("data").cloned().unwrap_or(json!({}));
        let token = crate::modules::or_str(&data, "token", "");
        let userid = crate::modules::or_str(&data, "userid", "");
        res.cookie.push(format!("token={}", token));
        res.cookie.push(format!("userid={}", userid));
        if body.get("token").is_none() {
            body["token"] = json!(token);
        }
        if body.get("userid").is_none() {
            body["userid"] = json!(userid);
        }
        let t1 = crate::modules::or_str(&data, "t1", "");
        if !t1.is_empty() {
            res.cookie.push(format!("t1={}", t1));
            if body.get("t1").is_none() {
                body["t1"] = json!(t1);
            }
        }
        let vip_token = crate::modules::or_str(&data, "vip_token", "");
        if !vip_token.is_empty() {
            res.cookie.push(format!("vip_token={}", vip_token));
            if body.get("vip_token").is_none() {
                body["vip_token"] = json!(vip_token);
            }
        }
        if let Some(vt) = data.get("vip_type") {
            if !vt.is_null() {
                res.cookie.push(format!("vip_type={}", crate::util::js_string(Some(vt))));
                if body.get("vip_type").is_none() {
                    body["vip_type"] = vt.clone();
                }
            }
        }
    }
    res.body = BodyValue::Json(body);
    Ok(res)
}

/// login_qr_create.js → /login/qr/create（生成登录二维码 PNG）。
pub fn handle_qr_create(q: &Value, _ctx: &Ctx) -> Result<ModuleResponse, ModuleResponse> {
    let url = format!(
        "https://h5.kugou.com/apps/loginQRCode/html/index.html?qrcode={}",
        q_str(q, "key", "")
    );
    let base64 = if q_truthy(q, "qrimg") {
        qr_png_data_url(&url).unwrap_or_default()
    } else {
        String::new()
    };
    let body = json!({
        "code": 200,
        "data": { "url": url, "base64": base64 },
    });
    Ok(ModuleResponse {
        status: 200,
        body: BodyValue::Json(body),
        cookie: Vec::new(),
        headers: HashMap::new(),
    })
}

/// login_qr_key.js → /login/qr/key（二维码 key 生成）。
pub fn qr_key_params(q: &Value, identity: Platform) -> Value {
    let appid = if q_str(q, "type", "") == "web" { 1014 } else { 1001 };
    json!({
        "appid": appid,
        "type": 1,
        "plat": 4,
        "qrcode_txt": format!(
            "https://h5.kugou.com/apps/loginQRCode/html/index.html?appid={}&",
            identity.appid()
        ),
        "srcappid": 2919,
    })
}

pub fn handle_qr_key(q: &Value, ctx: &Ctx) -> Result<ModuleResponse, ModuleResponse> {
    let identity = ctx.identity;
    forward(
        q, ctx, "GET", "/v2/qrcode", Some("https://login-user.kugou.com"),
        Some(qr_key_params(q, identity)),
        None, "web", &[], false, false,
    )
}

/// 构造 /v5/login_by_token 的请求体，返回 (body, 本次随机 AES 临时 key)。
/// 抽成纯函数便于单测校验各字段类型（尤其 p3 必须是 hex 字符串）。
fn build_token_refresh_body(
    q: &Value,
    date_now: i64,
    identity: Platform,
) -> (Map<String, Value>, String) {
    let token = {
        let p = q_str(q, "token", "");
        if !p.is_empty() {
            p
        } else {
            c_str(q, "token")
        }
    };
    let userid = {
        let p = q_str(q, "userid", "");
        if !p.is_empty() {
            p
        } else {
            c_str(q, "userid")
        }
    };
    let userid = if userid.is_empty() { "0".to_string() } else { userid };
    let (p3_key, p3_iv) = match identity {
        Platform::Lite => ("c24f74ca2820225badc01946dba4fdf7", "adc01946dba4fdf7"),
        Platform::Standard => (STANDARD_T3_KEY, STANDARD_T3_IV),
    };
    let encrypt = aes_hex(
        &crate::util::json_stringify(&json!({ "clienttime": date_now / 1000, "token": token })),
        Some(p3_key),
        Some(p3_iv),
    );
    let encrypt_params = aes_hex("{}", None, None);
    let key = encrypt_params.1.unwrap_or_default();
    let pk = rsa_pk(&json!({ "clienttime_ms": date_now, "key": key }), identity);
    let dfid = {
        let c = c_str(q, "dfid");
        if c.is_empty() {
            "-".to_string()
        } else {
            c
        }
    };
    let mut m = Map::new();
    m.insert("dfid".into(), json!(dfid));
    // p3 是 AES 密文 hex 字符串本身（见 KuGouMusicApi login_token.js：固定
    // key/iv 时 cryptoAesEncrypt 直接返回 hex 字符串）。此前误写成
    // {"str": hex} 对象，上游无法解密出 clienttime/token，续期一律返回
    // 20018（token api error），导致扫码登录后永远拿不到 vip_token。
    m.insert("p3".into(), json!(encrypt.0));
    m.insert("plat".into(), json!(1));
    if identity == Platform::Lite {
        let t2 = lite_t2(&format!(
            "{}|0f607264fc6318a92b9e13c65db7cd3c|{}|{}|{}",
            c_str(q, "KUGOU_API_GUID"),
            c_str(q, "KUGOU_API_MAC"),
            c_str(q, "KUGOU_API_DEV"),
            date_now
        ));
        let t1_src = {
            let c = c_str(q, "t1");
            if !c.is_empty() {
                format!("{}|{}", c, date_now)
            } else {
                format!("|{}", date_now)
            }
        };
        let t1 = lite_t1(&t1_src);
        m.insert("t1".into(), json!(t1));
        m.insert("t2".into(), json!(t2));
    } else {
        m.insert("t1".into(), json!(0));
        m.insert("t2".into(), json!(0));
    }
    m.insert("t3".into(), json!(STANDARD_T3_PLACEHOLDER));
    m.insert("pk".into(), json!(pk));
    m.insert("params".into(), json!(encrypt_params.0));
    m.insert("userid".into(), json!(userid));
    m.insert("clienttime_ms".into(), json!(date_now));
    if identity == Platform::Lite {
        m.insert("dev".into(), json!(c_str(q, "KUGOU_API_DEV")));
        // 概念版官方登录体还会带 gitversion；补上与 kugou_sdk/官方一致的字段，
        // 降低续期请求被上游按异常客户端拒绝（20018）的概率。
        m.insert("gitversion".into(), json!("5f0b7c4"));
    }
    (m, key)
}

/// login_token.js → /login/token（刷新登录）。
pub fn handle_token(q: &Value, ctx: &Ctx) -> Result<ModuleResponse, ModuleResponse> {
    let date_now = now_ms();
    let (m, key) = build_token_refresh_body(q, date_now, ctx.identity);
    let mut res = forward(
        q, ctx, "POST", "/v5/login_by_token", Some("http://login.user.kugou.com"),
        None, Some(Value::Object(m)), "android", &[], false, false,
    )?;
    let mut body = res.body.to_json();
    let status_ok = body.get("status").and_then(|v| v.as_i64()) == Some(1)
        || body.get("status").and_then(|v| v.as_f64()) == Some(1.0);
    if status_ok {
        if let Some(secu) = body
            .get("data")
            .and_then(|d| d.get("secu_params"))
            .and_then(|v| v.as_str())
            .map(String::from)
        {
            apply_secu_params(&mut body, &mut res.cookie, &secu, &key);
        }
        let data = body.get("data").cloned().unwrap_or(json!({}));
        res.cookie.push(format!(
            "t1={}",
            crate::modules::or_str(&data, "t1", "undefined")
        ));
        res.cookie.push(format!(
            "token={}",
            crate::modules::or_str(&data, "token", "undefined")
        ));
        res.cookie
            .push(format!("userid={}", crate::modules::or_num(&data, "userid", 0)));
        res.cookie
            .push(format!("vip_type={}", crate::modules::or_num(&data, "vip_type", 0)));
        res.cookie
            .push(format!("vip_token={}", crate::modules::or_str(&data, "vip_token", "")));
    }
    res.body = BodyValue::Json(body);
    Ok(res)
}

/// qrcode.toDataURL(url) 等价实现：PNG base64 data URL。
fn qr_png_data_url(url: &str) -> Result<String, String> {
    use qrcode::QrCode;
    let code =
        QrCode::with_error_correction_level(url.as_bytes(), qrcode::EcLevel::M).map_err(|e| e.to_string())?;
    let img = code
        .render::<image::Luma<u8>>()
        .min_dimensions(200, 200)
        .build();
    let mut buf: Vec<u8> = Vec::new();
    image::DynamicImage::ImageLuma8(img)
        .write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(format!("data:image/png;base64,{}", base64_encode(&buf)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 上游契约回归：四元组透传 + h5 RSA token 格式（'h5' + 1024 位模长 256 hex 大写）。
    /// 回归背景：旧实现用 AES 加密 token 且把四元组硬编码成本机值，
    /// 上游匹配不到目标设备，kick 永远踢不掉选中的那台。
    #[test]
    fn kick_params_pass_through_target_quadruple() {
        let q = json!({
            "cookie": { "token": "tok123", "userid": "42", "KUGOU_API_GUID": "guid-abc" },
            "t_mid": "TARGET_MID",
            "t": "1728000000000",
            "t_appid": "3116",
            "t_clientver": "10597",
        });
        let p = build_kick_params(&q, Platform::Lite);
        assert_eq!(p["t_mid"], json!("TARGET_MID"));
        assert_eq!(p["t"], json!("1728000000000"));
        assert_eq!(p["t_appid"], json!("3116"));
        assert_eq!(p["t_clientver"], json!("10597"));
        assert_eq!(p["userid"], json!(42));
        let token = p["token"].as_str().unwrap();
        assert!(token.starts_with("h5"), "token 必须带 h5 前缀: {token}");
        let hex_part = &token[2..];
        assert_eq!(hex_part.len(), 256, "RSA 无填充 1024 位模长应为 256 hex");
        assert!(
            hex_part.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_lowercase()),
            "hex 必须全大写"
        );
        // 签名由管线按 encrypt_type="web" 补，构建函数不应预置
        assert!(p.get("signature").is_none());
        // web 签名对完整参数集生效（与 JS signatureWebParams(dataMap) 一致），
        // 这里仅核对管线签名输入的确定性：同一 q 两次构建除 clienttime 外不变。
        let p2 = build_kick_params(&q, Platform::Lite);
        assert_eq!(p["token"], p2["token"], "RSA 无填充是确定性的");
        assert_eq!(p["t_mid"], p2["t_mid"]);
    }

    /// 四元组缺失时回退本机 guid 派生值（保持旧调用方式可用）。
    #[test]
    fn kick_params_fallback_to_local_identity() {
        let q = json!({
            "cookie": { "token": "tok123", "KUGOU_API_GUID": "guid-abc" },
        });
        let p = build_kick_params(&q, Platform::Lite);
        // t_mid 兜底为本机 guid 原值（与旧实现一致）；mid 才是 guid 的 calculate_mid 派生
        assert_eq!(p["t_mid"], json!("guid-abc"));
        assert_eq!(p["mid"], json!(calculate_mid("guid-abc")));
        assert_eq!(p["t_appid"], json!("3116"));
        assert_eq!(p["t_clientver"], json!("10597"));
        assert_eq!(p["dfid"], json!("-"));
        assert_eq!(p["uuid"], json!("-"));
    }

}

// ---------------------------------------------------------------------------
// login_qr_authorize.js → /login/qr/authorize（已登录账号授权二维码对应的新设备）
// 上游 H5 loginQRCode 行为：先 /v2/scan 登记扫码，再 /v2/authorize 完成授权；
// 两跳都用 web 盐签名，且请求体（JSON 字符串）参与签名计算。
// ---------------------------------------------------------------------------

/// 把 `qrcode/appid/authorized` 合并进响应 `data`（上游同一处理）。
fn merge_authorize_data(body: &mut Value, qrcode: &str, appid: &str, authorized: bool) {
    if body.get("data").map(|d| d.is_object()).unwrap_or(false) {
        if let Some(data) = body.get_mut("data").and_then(|d| d.as_object_mut()) {
            data.insert("qrcode".into(), json!(qrcode));
            data.insert("appid".into(), json!(appid));
            data.insert("authorized".into(), json!(authorized));
        }
    }
}

pub fn handle_qr_authorize(q: &Value, ctx: &Ctx) -> Result<ModuleResponse, ModuleResponse> {
    let identity = ctx.identity;
    let qrcode = q_str(q, "qrcode", "");
    // 上游正则：^[\w-]+$
    if qrcode.is_empty()
        || !qrcode
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(ModuleResponse {
            status: 400,
            body: BodyValue::Json(json!({
                "status": 0,
                "error_code": 400,
                "msg": "缺少有效的 qrcode 参数",
            })),
            cookie: Vec::new(),
            headers: HashMap::new(),
        });
    }
    let token = c_str(q, "token");
    let userid = c_str(q, "userid");
    if token.is_empty() || userid.is_empty() {
        return Err(ModuleResponse {
            status: 400,
            body: BodyValue::Json(json!({
                "status": 0,
                "error_code": 400,
                "msg": "cookie 中缺少已登录账号的 token 或 userid",
            })),
            cookie: Vec::new(),
            headers: HashMap::new(),
        });
    }
    // appid 不校验，未传时用当前平台配置；最终必须与 token 所属平台一致（否则 20018）
    let request_appid = {
        let v = q_str(q, "appid", "");
        if v.is_empty() {
            identity.appid().to_string()
        } else {
            v
        }
    };
    let plat = if q_num(q, "plat", 1) == 2 { 2 } else { 1 };
    let body = json!({
        "plat": plat,
        "userid": userid,
        "token": token,
        "qrcode": qrcode,
        "type": 1,
    })
    .to_string();

    let send = |path: &str| -> Result<ModuleResponse, ModuleResponse> {
        let opts = crate::request::RequestOptions::new(path)
            .post(path)
            .base_url("https://login-user.kugou.com")
            .params(json!({
                "appid": request_appid,
                "srcappid": crate::concept::SRC_APPID,
                "clientver": identity.clientver(),
            }))
            .string_body(body.clone())
            .encrypt_type("web")
            .cookie(q_cookie(q))
            .header("Content-Type", "application/json");
        ctx.send(&opts)
    };

    let scan = send("/v2/scan")?;
    let mut scan_body = scan.body.to_json();
    let scan_ok = scan_body.get("status").and_then(|v| v.as_i64()) == Some(1);
    let scan_userid = scan_body
        .get("data")
        .and_then(|d| d.get("userid"))
        .map(crate::helper::js_coerce)
        .unwrap_or_default();
    if !scan_ok || scan_userid != userid {
        merge_authorize_data(&mut scan_body, &qrcode, &request_appid, false);
        return Ok(ModuleResponse {
            status: scan.status,
            body: BodyValue::Json(scan_body),
            cookie: scan.cookie,
            headers: scan.headers,
        });
    }

    let auth = send("/v2/authorize")?;
    let mut auth_body = auth.body.to_json();
    let auth_ok = auth_body.get("status").and_then(|v| v.as_i64()) == Some(1);
    let auth_userid = auth_body
        .get("data")
        .and_then(|d| d.get("userid"))
        .map(crate::helper::js_coerce)
        .unwrap_or_default();
    let authorized = auth_ok && auth_userid == userid;
    merge_authorize_data(&mut auth_body, &qrcode, &request_appid, authorized);
    Ok(ModuleResponse {
        status: auth.status,
        body: BodyValue::Json(auth_body),
        cookie: auth.cookie,
        headers: auth.headers,
    })
}

#[cfg(test)]
mod token_refresh_body_tests {
    use super::*;

    #[test]
    fn p3_is_hex_string_not_object() {
        let q = json!({
            "token": "0123456789abcdef0123456789abcdef",
            "userid": "1744569597",
            // 与本地服务 build_query 的结果一致：设备标识与 dfid/t1 都在 cookie 对象里。
            "cookie": {
                "dfid": "device-dfid",
                "KUGOU_API_GUID": "41c8f34a-4c62-e2be-f84f-4e8cbaca7098",
                "KUGOU_API_MAC": "02:00:00:00:00:00",
                "KUGOU_API_DEV": "2KBVPA2SJB",
                "t1": "prev-t1-hex",
            },
        });
        let (body, key) = build_token_refresh_body(&q, 1_700_000_000_000, Platform::Lite);
        // 上游 login_token.js 在固定 key/iv 时直接返回 hex 字符串；
        // 若误写成 {"str": hex} 对象，上游无法解密 p3，续期必回 20018。
        let p3 = body.get("p3").expect("p3 field");
        assert!(p3.is_string(), "p3 must be a hex string, got {p3}");
        let p3_hex = p3.as_str().unwrap();
        assert!(!p3_hex.is_empty());
        assert!(p3_hex.chars().all(|c| c.is_ascii_hexdigit()));
        // 解密 p3 应得到 {clienttime, token}
        let plain = crate::crypto::crypto_aes_decrypt(
            p3_hex,
            "c24f74ca2820225badc01946dba4fdf7",
            Some("adc01946dba4fdf7"),
        );
        assert_eq!(plain["token"], "0123456789abcdef0123456789abcdef");
        assert_eq!(plain["clienttime"], 1_700_000_000);
        // params 也是字符串，且用临时 key 能解出 {}
        let params = body.get("params").expect("params field");
        assert!(params.is_string());
        // 与上游 randomString(16).toLowerCase() 一致：临时 key 为 16 字符，
        // 实际 AES key/iv 由它的 MD5 hex 派生。
        assert_eq!(key.len(), 16);
        let decrypted = crate::crypto::crypto_aes_decrypt(params.as_str().unwrap(), &key, None);
        assert_eq!(decrypted, json!({}));
        // 其余字段类型与上游一致
        assert!(body.get("pk").unwrap().is_string());
        assert!(body.get("t1").unwrap().is_string());
        assert!(body.get("t2").unwrap().is_string());
        assert_eq!(body.get("plat"), Some(&json!(1)));
        assert_eq!(body.get("dev"), Some(&json!("2KBVPA2SJB")));
        assert_eq!(body.get("gitversion"), Some(&json!("5f0b7c4")));
        assert_eq!(body.get("userid"), Some(&json!("1744569597")));
        assert_eq!(body.get("dfid"), Some(&json!("device-dfid")));
        assert_eq!(body.get("clienttime_ms"), Some(&json!(1_700_000_000_000i64)));
    }

    #[test]
    fn standard_token_refresh_uses_standard_cipher_zero_t_and_no_lite_fields() {
        let q = json!({
            "token": "0123456789abcdef0123456789abcdef",
            "userid": "1744569597",
            "cookie": {
                "dfid": "device-dfid",
                "KUGOU_API_GUID": "41c8f34a-4c62-e2be-f84f-4e8cbaca7098",
                "KUGOU_API_MAC": "02:00:00:00:00:00",
                "KUGOU_API_DEV": "2KBVPA2SJB",
                "t1": "prev-t1-hex",
            },
        });
        let (body, key) = build_token_refresh_body(&q, 1_700_000_000_000, Platform::Standard);
        assert_eq!(body.get("t1"), Some(&json!(0)));
        assert_eq!(body.get("t2"), Some(&json!(0)));
        assert_eq!(body.get("t3"), Some(&json!(STANDARD_T3_PLACEHOLDER)));
        assert!(body.get("dev").is_none(), "标准版续期不发送 lite dev 字段");
        assert!(body.get("gitversion").is_none(), "标准版续期不发送 lite gitversion 字段");
        // p3 必须用标准版固定 key/iv 加密，用 lite key 解不出来。
        let p3 = body.get("p3").and_then(|v| v.as_str()).expect("p3 string");
        let plain = crate::crypto::crypto_aes_decrypt(p3, STANDARD_T3_KEY, Some(STANDARD_T3_IV));
        assert_eq!(plain["token"], "0123456789abcdef0123456789abcdef");
        assert_eq!(plain["clienttime"], 1_700_000_000);
        let lite_plain =
            crate::crypto::crypto_aes_decrypt(p3, "c24f74ca2820225badc01946dba4fdf7", Some("adc01946dba4fdf7"));
        assert_ne!(lite_plain["token"], json!("0123456789abcdef0123456789abcdef"));
        // params 仍由临时 key 解出 {}，pk 存在。
        let params = body.get("params").and_then(|v| v.as_str()).expect("params string");
        assert_eq!(crate::crypto::crypto_aes_decrypt(params, &key, None), json!({}));
        assert!(body.get("pk").and_then(|v| v.as_str()).is_some());
        assert_eq!(body.get("userid"), Some(&json!("1744569597")));
        assert_eq!(body.get("dfid"), Some(&json!("device-dfid")));
    }
}

#[cfg(test)]
mod identity_login_tests {
    use super::*;

    #[test]
    fn qr_params_follow_identity() {
        let q = json!({ "key": "qr-key", "cookie": { "KUGOU_API_DEV": "DEV1" } });
        let lite_key = qr_key_params(&q, Platform::Lite);
        let std_key = qr_key_params(&q, Platform::Standard);
        assert!(lite_key["qrcode_txt"].as_str().unwrap().contains("appid=3116&"));
        assert!(std_key["qrcode_txt"].as_str().unwrap().contains("appid=1005&"));
        assert_eq!(std_key["appid"], json!(1001));

        let lite_check = qr_check_params(&q, Platform::Lite);
        let std_check = qr_check_params(&q, Platform::Standard);
        assert_eq!(lite_check["appid"], json!(3116));
        assert_eq!(std_check["appid"], json!(1005));
        assert_eq!(std_check["dev"], json!("DEV1"));
        assert_eq!(std_check["qrcode"], json!("qr-key"));
    }

    #[test]
    fn standard_kick_params_use_standard_appid_clientver() {
        let q = json!({
            "cookie": { "token": "tok123", "userid": "42", "KUGOU_API_GUID": "guid-abc" },
        });
        let p = build_kick_params(&q, Platform::Standard);
        assert_eq!(p["appid"], json!(1005));
        assert_eq!(p["clientver"], json!(20489));
        assert_eq!(p["srcappid"], json!(2919));
    }
}
