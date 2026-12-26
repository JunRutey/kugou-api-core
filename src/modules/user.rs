//! user 系列：cloud / cloud_url / detail / follow / follow_message /
//! grade_info / history / listen / playlist / video_collect / video_love / vip_detail / info
//! 对应 JS module/user*.js

use crate::cache::now_epoch_secs;
use crate::config::{APP_ID, CLIENT_VER};
use crate::crypto::{
    base64_decode, crypto_md5_str, crypto_rsa_encrypt, md5_hex, playlist_aes_decrypt,
    playlist_aes_encrypt, rsa_encrypt2, rsa_encrypt2_with_key,
};
use crate::helper::{sign_cloud_key, sign_params_key, sign_params_key_for};
use crate::identity::Platform;
use crate::modules::{
    c_str, cookie_or_param_num, cookie_or_param_str, forward, param_or_cookie_str, q_cookie,
    q_num, q_raw_or, q_str, Ctx,
};
use crate::request::{create_request, raw_request, BodyData, BodyValue, ModuleResponse, RequestOptions};
use crate::util::json_stringify;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;

fn now_secs() -> i64 {
    now_epoch_secs() as i64
}

/// JS `cryptoRSAEncrypt({...}).toUpperCase()`。
fn rsa_pk_upper(obj: &Value, identity: Platform) -> String {
    crypto_rsa_encrypt(&json_stringify(obj), Some(identity.rsa_public_key())).to_uppercase()
}

/// user_cloud.js → /user/cloud（云盘歌曲列表，playlistAES + arraybuffer）。
pub fn handle_cloud(q: &Value, ctx: &Ctx) -> Result<ModuleResponse, ModuleResponse> {
    // JS `params?.userid || params?.cookie?.userid || 0`：保留字符串原值，
    // 全部缺失时才用数字 0。强转 i64 会让 RSA/AES 明文与 JS 版不一致，鉴权失败。
    let userid_raw = param_or_cookie_str(q, "userid", "");
    let userid: Value = if userid_raw.is_empty() { json!(0) } else { json!(userid_raw) };
    let token = param_or_cookie_str(q, "token", "");
    let mid = c_str(q, "KUGOU_API_MID");
    let clienttime = now_secs();

    // dataMap：JS `params.page ?? 1` / `params.pagesize ?? 30` 保留原始字符串，
    // 缺失时才用数字默认值（与 JSON.stringify 明文逐字节一致）。
    let dm = json!({
        "page": q_raw_or(q, "page", json!(1)),
        "pagesize": q_raw_or(q, "pagesize", json!(30)),
        "getkmr": 1,
    });
    let (key, aes_str) = playlist_aes_encrypt(&json_stringify(&dm));
    let p = rsa_encrypt2_with_key(ctx.identity.rsa_public_key(), &json_stringify(&json!({ "aes": key, "uid": userid, "token": token })))
        .to_uppercase();

    let mut pm: Map<String, Value> = Map::new();
    pm.insert("clienttime".to_string(), json!(clienttime));
    if !mid.is_empty() {
        pm.insert("mid".to_string(), json!(mid));
    }
    pm.insert(
        "key".to_string(),
        json!(sign_params_key_for(ctx.identity, &clienttime.to_string(), "", "")),
    );
    pm.insert("clientver".to_string(), json!(ctx.identity.clientver()));
    pm.insert("appid".to_string(), json!(ctx.identity.appid()));
    pm.insert("p".to_string(), json!(p));

    let opts = RequestOptions::new("/v1/get_list")
        .base_url("https://mcloudservice.kugou.com")
        .post("/v1/get_list")
        .params(Value::Object(pm.clone()))
        .bytes_body(base64_decode(&aes_str))
        .encrypt_type("android")
        .cookie(q_cookie(q))
        .response_type("arraybuffer")
        .clear_default_params(true)
        .not_signature(true);
    let res = ctx.send(&opts)?;
    let dec = playlist_aes_decrypt(&key, &res.body.to_base64());
    Ok(ModuleResponse {
        status: res.status,
        body: BodyValue::Json(dec),
        cookie: res.cookie,
        headers: res.headers,
    })
}

/// user_cloud_url.js → /user/cloud/url（获取云盘音乐 URL）。
pub fn handle_cloud_url(q: &Value, ctx: &Ctx) -> Result<ModuleResponse, ModuleResponse> {
    let hash = q_str(q, "hash", "").to_ascii_lowercase();
    let pm = json!({
        "hash": hash,
        "ssa_flag": "is_fromtrack",
        "version": "20102",
        "ssl": 0,
        // JS `params.album_audio_id ?? 0` / `params.audio_id ?? 0`：
        // 保留原始字符串（云盘上传歌曲依赖该字段），缺失才用数字 0。
        "album_audio_id": q_raw_or(q, "album_audio_id", json!(0)),
        "pid": 20026,
        "audio_id": q_raw_or(q, "audio_id", json!(0)),
        // 云盘文件各自有 kv_id（列表接口返回），请求音质需与文件匹配，
        // 支持前端透传 kv_id，默认 2（JS 版历史默认值）。
        "kv_id": q_raw_or(q, "kv_id", json!(2)),
        "key": sign_cloud_key(&hash, "20026"),
        "bucket": "musicclound",
        "name": q_str(q, "name", ""),
        "with_res_tag": 0,
    });
    forward(
        q, ctx, "GET", "/bsstrackercdngz/v2/query_musicclound_url", None,
        Some(pm), None, "android", &[], false, false,
    )
}

/// user_cloud_upload.js → /user/cloud/upload（上传音乐文件到云盘）。
///
/// 5 步流程（对齐 JS 版）：
///   1. GET bssulbig.kugou.com/v2/authorization         → authorization
///   2. POST bssulbig.kugou.com/multipart/initiate/music → external_host + upload_id
///      （upload_id 为空表示文件已在服务器 → 秒传，跳过 3/4）
///   3. POST {external_host}/multipart/upload            → 4MB/片 上传分片
///   4. POST {external_host}/multipart/complete          → 完成上传
///   5. POST mcloudservice.kugou.com/v1/add_files        → playlistAES+RSA 添加到云盘
///
/// 请求体为前端透传的文件二进制（application/octet-stream）。
/// 步骤 1-4 用 raw_request（无签名，对齐 JS 版原生 axios）；步骤 5 走签名工厂。
///
/// 响应为 **NDJSON 进度流**（application/x-ndjson，chunked）：步骤 1/2 失败仍走
/// 非 200 JSON 错误响应；initiate 成功后立即返回 200 流式响应，步骤 3/4/5 在
/// worker 线程执行并逐行推送：
///   {"type":"stage","name":"matching|finalizing"}
///   {"type":"progress","uploaded":N,"total":M}   （秒传时附 "stage":"instant"）
///   {"type":"result","data":{...}}                （恒为最后一行，data 含
///                                                  add_files 响应 + uploadInfo + matchInfo）
/// 可选 query 参数 `match=1|true`：上传前按文件 MD5 调 KMR 曲库匹配
/// （见 [kmr_match_hash]），命中后把 album_audio_id/audio_id 写入 add_files，
/// 云盘列表即显示官方歌名/歌手并具备官方歌词、封面等能力；未命中静默降级。
pub fn handle_cloud_upload(q: &Value, ctx: &Ctx) -> Result<ModuleResponse, ModuleResponse> {
    // userid 必须为字符串（步骤 5 RSA 加密时服务端校验 uid 类型）
    let userid = param_or_cookie_str(q, "userid", "");
    let token = param_or_cookie_str(q, "token", "");
    let mid = c_str(q, "KUGOU_API_MID");
    let version = CLIENT_VER.to_string();
    let bucket = "musicclound".to_string();

    // 文件二进制数据（octet-stream body）。Arc 引用计数零拷贝地 move 进 worker。
    let file_data: Arc<[u8]> = ctx.body_bytes.clone().unwrap_or_default();
    if file_data.is_empty() {
        return Err(ModuleResponse {
            status: 400,
            body: BodyValue::Json(json!({ "status": 0, "msg": "请通过请求体传入文件二进制数据" })),
            cookie: Vec::new(),
            headers: HashMap::new(),
        });
    }

    // filename 即文件 MD5（小写），可传覆盖，默认自动计算
    let filename = {
        let f = q_str(q, "filename", "").to_ascii_lowercase();
        if f.is_empty() { md5_hex(&file_data) } else { f }
    };
    // 扩展名（自动去掉点号），默认 mp3
    let extendname = q_str(q, "extendname", "mp3").trim_start_matches('.').to_string();
    let author_name = q_str(q, "author_name", "");
    let name = {
        let n = q_str(q, "name", "");
        if n.is_empty() {
            let prefix = if author_name.is_empty() {
                String::new()
            } else {
                format!("{} - ", author_name)
            };
            format!("{}{}.{}", prefix, filename, extendname)
        } else {
            n
        }
    };

    // 模拟客户端随机 KG-THash（固定 7 位 hex）
    let thash = format!("{:07x}", (now_epoch_secs() as u64) & 0x0FFF_FFFF);
    let mut base_headers: HashMap<String, String> = HashMap::new();
    base_headers.insert("User-Agent".to_string(), "Android15-1070-10672-201-0-wifi".to_string());
    base_headers.insert("KG-RC".to_string(), "1".to_string());
    base_headers.insert("KG-Rec".to_string(), "1".to_string());
    base_headers.insert("KG-THash".to_string(), thash);

    // ========== 步骤1 获取上传授权 ==========
    let auth_res = raw_request(
        "GET",
        "http://bssulbig.kugou.com/v2/authorization",
        &json!({ "version": version, "userid": userid, "filename": filename, "token": token, "appid": APP_ID, "method": "POST", "bucket": bucket }),
        BodyData::None,
        &base_headers,
    ).map_err(|e| e)?;
    let authorization = auth_res
        .body
        .to_json()
        .get("data")
        .and_then(|d| d.get("authorization"))
        .and_then(|a| a.as_str())
        .unwrap_or_default()
        .to_string();
    if authorization.is_empty() {
        return Err(ModuleResponse {
            status: 502,
            body: BodyValue::Json(json!({ "status": 0, "msg": "获取上传授权失败" })),
            cookie: Vec::new(),
            headers: HashMap::new(),
        });
    }

    // ========== 步骤2 初始化分片上传 ==========
    let mut init_headers = base_headers.clone();
    init_headers.insert("Authorization".to_string(), authorization.clone());
    let init_res = raw_request(
        "POST",
        "http://bssulbig.kugou.com/multipart/initiate/music",
        &json!({ "version": version, "extendname": extendname, "userid": userid, "filename": filename, "appid": APP_ID, "bucket": bucket }),
        BodyData::None,
        &init_headers,
    ).map_err(|e| e)?;
    let init_json = init_res.body.to_json();
    let external_host = init_json
        .get("data")
        .and_then(|d| d.get("external_host"))
        .and_then(|h| h.as_str())
        .unwrap_or_default()
        .to_string();
    let upload_id = init_json
        .get("data")
        .and_then(|d| d.get("upload_id"))
        .and_then(|u| u.as_str())
        .unwrap_or_default()
        .to_string();

    // ========== 进入流式阶段：initiate 已成功，立即返回 200 NDJSON 流 ==========
    // 步骤 3/4/5（分片/完成/add_files，含可选 KMR 匹配）全部移交 worker 线程，
    // 逐行推送进度；客户端断开（接收端被丢弃）时 send 报错，worker 随即中止。
    let want_match = {
        let m = q_str(q, "match", "").to_ascii_lowercase();
        m == "1" || m == "true"
    };
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    let job = CloudUploadJob {
        tx,
        file_data,
        authorization,
        external_host,
        upload_id,
        version,
        userid,
        token,
        mid,
        bucket,
        extendname,
        name,
        author_name,
        filename,
        base_headers,
        cookie: q_cookie(q),
        want_match,
        bitrate: q_num(q, "bitrate", 4),
        audio_id: q_num(q, "audio_id", 0),
        album_audio_id: q_num(q, "album_audio_id", 0),
        timelen: q_num(q, "timelen", 0),
        list_ver: q_num(q, "list_ver", 0),
    };
    if std::thread::Builder::new()
        .name("cloud-upload".into())
        .stack_size(256 * 1024)
        .spawn(move || run_cloud_upload_worker(job))
        .is_err()
    {
        return Err(ModuleResponse {
            status: 500,
            body: BodyValue::Json(json!({ "status": 0, "msg": "上传线程创建失败" })),
            cookie: Vec::new(),
            headers: HashMap::new(),
        });
    }

    Ok(ModuleResponse {
        status: 200,
        body: BodyValue::Stream(Box::new(ChannelReader::new(rx))),
        cookie: Vec::new(),
        headers: HashMap::from([(
            "content-type".to_string(),
            "application/x-ndjson".to_string(),
        )]),
    })
}

/// 云盘上传 worker 的全部入参（handle_cloud_upload 步骤 1/2 成功后构建）。
struct CloudUploadJob {
    tx: Sender<Vec<u8>>,
    file_data: Arc<[u8]>,
    authorization: String,
    external_host: String,
    upload_id: String,
    version: String,
    userid: String,
    token: String,
    mid: String,
    bucket: String,
    extendname: String,
    name: String,
    author_name: String,
    filename: String,
    base_headers: HashMap<String, String>,
    cookie: Value,
    want_match: bool,
    bitrate: i64,
    audio_id: i64,
    album_audio_id: i64,
    timelen: i64,
    list_ver: i64,
}

/// 向进度流写一行 NDJSON（JSON + '\n'）。返回 false = 客户端已断开。
fn send_ndjson(tx: &Sender<Vec<u8>>, v: &Value) -> bool {
    let mut line = json_stringify(v).into_bytes();
    line.push(b'\n');
    tx.send(line).is_ok()
}

/// 从上游错误响应提取人读的 msg（无则回退 HTTP 状态码）。
fn extract_err_msg(e: &ModuleResponse) -> String {
    let j = e.body.to_json();
    match j.get("msg") {
        Some(Value::String(s)) if !s.is_empty() => s.clone(),
        Some(v @ Value::Object(_)) => json_stringify(v),
        _ => format!("HTTP {}", e.status),
    }
}

/// worker 主体：分片上传 → 完成 → add_files（含可选 KMR 匹配），
/// 每完成一个阶段向进度流推送一行 NDJSON。任一步失败都保证写出
/// result 行（data.status = 0 + msg）再退出，客户端不会读到半截响应。
fn run_cloud_upload_worker(job: CloudUploadJob) {
    let CloudUploadJob {
        tx,
        file_data,
        authorization,
        external_host,
        upload_id,
        version,
        userid,
        token,
        mid,
        bucket,
        extendname,
        name,
        author_name,
        filename,
        base_headers,
        cookie,
        want_match,
        bitrate,
        audio_id,
        album_audio_id,
        timelen,
        list_ver,
    } = job;
    // 发送失败 = 客户端已断开（HTTP 连接关闭），立即中止上传。
    macro_rules! emit {
        ($v:expr) => {
            if !send_ndjson(&tx, &$v) {
                eprintln!(
                    "[CloudUpload] 客户端已断开，中止上传 hash={}",
                    &filename[..filename.len().min(8)]
                );
                return;
            }
        };
    }

    let total = file_data.len() as i64;
    eprintln!(
        "[CloudUpload] 开始 hash={}… size={} match={} instant={}",
        &filename[..filename.len().min(8)],
        total,
        want_match,
        upload_id.is_empty()
    );

    // ---------- 可选：KMR 曲库匹配（best-effort，失败静默降级为普通上传） ----------
    let mut match_audio_id = 0i64;
    let mut match_album_audio_id = 0i64;
    let mut match_info = json!({ "matched": false });
    if want_match {
        emit!(json!({ "type": "stage", "name": "matching" }));
        match kmr_match_hash(&cookie, &filename) {
            Some(m) => {
                let ai = m.get("audio_id").and_then(Value::as_i64).unwrap_or(0);
                let aa = m.get("album_audio_id").and_then(Value::as_i64).unwrap_or(0);
                if ai > 0 || aa > 0 {
                    eprintln!(
                        "[CloudUpload] 曲库匹配命中 audio_id={} album_audio_id={}",
                        ai, aa
                    );
                    match_audio_id = ai;
                    match_album_audio_id = aa;
                    match_info = json!({
                        "matched": true,
                        "audio_id": ai,
                        "album_audio_id": aa,
                        "audio_name": m.get("audio_name").cloned().unwrap_or(json!("")),
                        "author_name": m.get("author_name").cloned().unwrap_or(json!("")),
                    });
                }
            }
            None => {
                eprintln!("[CloudUpload] 曲库匹配未命中/失败，按普通上传继续");
            }
        }
    }

    // ---------- 步骤3/4：分片上传与完成（秒传时跳过） ----------
    if upload_id.is_empty() {
        // 秒传：文件已在服务器（服务端按 MD5 判定）
        emit!(json!({ "type": "progress", "stage": "instant", "uploaded": total, "total": total }));
    } else {
        let part_size: usize = 1024 * 1024 * 4;
        let part_count = (file_data.len() + part_size - 1) / part_size;
        let mut upload_headers = base_headers.clone();
        upload_headers.insert("Authorization".to_string(), authorization.clone());
        upload_headers.insert(
            "Content-Type".to_string(),
            "application/octet-stream".to_string(),
        );
        for i in 0..part_count {
            let start = i * part_size;
            let end = ((i + 1) * part_size).min(file_data.len());
            let part = file_data[start..end].to_vec();
            let upload_res = match raw_request(
                "POST",
                &format!("http://{}/multipart/upload", external_host),
                &json!({ "version": version, "userid": userid, "filename": filename, "appid": APP_ID, "upload_id": upload_id, "partnumber": i + 1, "bucket": bucket }),
                BodyData::Bytes(part),
                &upload_headers,
            ) {
                Ok(r) => r,
                Err(e) => {
                    let msg = format!("分片上传失败: part {} ({})", i + 1, extract_err_msg(&e));
                    eprintln!("[CloudUpload] {}", msg);
                    emit!(json!({ "type": "result", "data": { "status": 0, "msg": msg } }));
                    return;
                }
            };
            let ok = upload_res.body.to_json().get("status").and_then(|s| s.as_i64()) == Some(1);
            if !ok {
                let msg = format!("分片上传失败: part {}", i + 1);
                eprintln!("[CloudUpload] {}", msg);
                emit!(json!({ "type": "result", "data": { "status": 0, "msg": msg } }));
                return;
            }
            let uploaded = ((i + 1) * part_size).min(file_data.len()) as i64;
            emit!(json!({ "type": "progress", "uploaded": uploaded, "total": total }));
        }

        // 步骤4 完成上传
        emit!(json!({ "type": "stage", "name": "finalizing" }));
        let mut complete_headers = base_headers.clone();
        complete_headers.insert("Authorization".to_string(), authorization.clone());
        let complete_res = match raw_request(
            "POST",
            &format!("http://{}/multipart/complete", external_host),
            &json!({ "filename": filename, "bucket": bucket, "if_id3": 1, "upload_id": upload_id, "userid": userid, "md5": filename, "version": version, "appid": APP_ID, "partnumber": part_count }),
            BodyData::None,
            &complete_headers,
        ) {
            Ok(r) => r,
            Err(e) => {
                let msg = format!("完成上传失败 ({})", extract_err_msg(&e));
                eprintln!("[CloudUpload] {}", msg);
                emit!(json!({ "type": "result", "data": { "status": 0, "msg": msg } }));
                return;
            }
        };
        let ok = complete_res.body.to_json().get("status").and_then(|s| s.as_i64()) == Some(1);
        if !ok {
            let msg = "完成上传失败".to_string();
            eprintln!("[CloudUpload] {}", msg);
            emit!(json!({ "type": "result", "data": { "status": 0, "msg": msg } }));
            return;
        }
    }

    // ---------- 步骤5 添加文件到云盘（AES 加密 body + RSA 加密密钥） ----------
    // 数字字段必须为 number 类型（字符串会导致上游 500）；
    // 匹配命中且调用方未显式传 ID 时，用 KMR 返回的官方 ID 关联云盘文件。
    let final_audio_id = if audio_id > 0 { audio_id } else { match_audio_id };
    let final_album_audio_id = if album_audio_id > 0 {
        album_audio_id
    } else {
        match_album_audio_id
    };

    let clienttime = now_secs();
    let aes_encrypt = playlist_aes_encrypt(&json_stringify(&json!({
        "data": [
            {
                "name": name,
                "ext": extendname,
                "author_name": author_name,
                "hash": filename,
                "hash_std": filename,
                "audio_id": final_audio_id,
                "bitrate": bitrate,
                "album_audio_id": final_album_audio_id,
                "size": file_data.len() as i64,
                "timelen": timelen,
            }
        ],
        "list_ver": list_ver,
    })));
    let p = rsa_encrypt2(&json_stringify(&json!({
        "aes": aes_encrypt.0,
        "uid": if userid.is_empty() { json!(0) } else { json!(userid) },
        "token": token,
    }))).to_uppercase();

    let mut pm: Map<String, Value> = Map::new();
    pm.insert("clienttime".to_string(), json!(clienttime));
    if !mid.is_empty() {
        pm.insert("mid".to_string(), json!(mid));
    }
    pm.insert(
        "key".to_string(),
        json!(sign_params_key(&clienttime.to_string(), APP_ID, "")),
    );
    pm.insert("clientver".to_string(), json!(CLIENT_VER));
    pm.insert("appid".to_string(), json!(APP_ID));
    pm.insert("p".to_string(), json!(p));

    let opts = RequestOptions::new("/v1/add_files")
        .base_url("https://mcloudservice.kugou.com")
        .post("/v1/add_files")
        .params(Value::Object(pm))
        .bytes_body(base64_decode(&aes_encrypt.1))
        .encrypt_type("android")
        .cookie(cookie)
        .response_type("arraybuffer")
        .clear_default_params(true)
        .not_signature(true);
    // worker 线程内直调签名工厂（Ctx::send 仅是 ip 透传 + create_request 薄包装）。
    let res = match create_request(&opts) {
        Ok(r) => r,
        Err(e) => {
            let msg = format!("添加到云盘失败: {}", extract_err_msg(&e));
            eprintln!("[CloudUpload] {}", msg);
            emit!(json!({ "type": "result", "data": { "status": 0, "msg": msg } }));
            return;
        }
    };

    // 尝试解密响应；解密结果为非 JSON（乱码字符串）时回退明文 JSON，
    // 与 JS 版 try/decrypt → catch → JSON.parse 的兜底行为一致。
    let mut body = if res.status == 200 {
        let dec = playlist_aes_decrypt(&aes_encrypt.0, &res.body.to_base64());
        match dec {
            Value::String(_) => res.body.to_json(),
            other => other,
        }
    } else {
        res.body.to_json()
    };

    // 附带整个上传流程的关键信息（hash/大小/匹配结果），便于排查与前端展示
    if let Some(obj) = body.as_object_mut() {
        obj.insert(
            "uploadInfo".to_string(),
            json!({
                "hash": filename,
                "filesize": file_data.len(),
            }),
        );
        obj.insert("matchInfo".to_string(), match_info);
    }
    eprintln!(
        "[CloudUpload] 完成 status={}",
        body.get("status").and_then(Value::as_i64).unwrap_or(0)
    );
    emit!(json!({ "type": "result", "data": body }));
}

/// mpsc 接收端 → `Read` 适配器：worker 每写一行 NDJSON，tiny_http 的 respond
/// 就能立刻读到并发给客户端（真正的边上传边回传进度）。
/// channel 关闭（worker 结束/中止）→ EOF。
struct ChannelReader {
    rx: mpsc::Receiver<Vec<u8>>,
    buf: Vec<u8>,
    pos: usize,
}

impl ChannelReader {
    fn new(rx: mpsc::Receiver<Vec<u8>>) -> Self {
        ChannelReader {
            rx,
            buf: Vec::new(),
            pos: 0,
        }
    }
}

impl std::io::Read for ChannelReader {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.pos >= self.buf.len() {
            match self.rx.recv() {
                Ok(chunk) => {
                    self.buf = chunk;
                    self.pos = 0;
                }
                Err(_) => return Ok(0), // sender 已 drop → EOF
            }
        }
        let n = (self.buf.len() - self.pos).min(out.len());
        out[..n].copy_from_slice(&self.buf[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

/// 上游 user_cloud_match.js（云盘上传前曲库匹配）的 Rust 端口。
///
/// 三方对照（2026-10-11，MakcRe/KuGouMusicApi@main）：
/// - 文档契约：`/user/cloud/match`（hash 参数或请求体计算 MD5）；
/// - 上游 JS：POST `http://kmr.service.kugou.com/v2/album_audio/audio`，头
///   `x-router: kmr.service.kugou.com`；dataMap = {appid: 3116, clienttime(秒),
///   clientver: 11440, data: [{hash}], dfid, key: signParamsKey(clienttime,
///   appid, clientver), mid, show_privilege: 0, show_author_alias: 0,
///   show_rel_album_audio_info: 0, show_remarks: 0}；encryptType android +
///   clearDefaultParams + notSignature；
/// - 本仓差异：不注册独立路由（Dart 契约为 /user/cloud/upload 的 `match`
///   参数），仅单 hash（上传场景逐文件调用）；appid/clientver 走
///   sign_params_key 的默认值（3116/11440，与上游一致，同 audio.rs）。
///
/// 返回归一化后的首个匹配项（见 [normalize_match_candidate]），未命中/失败为 None。
fn kmr_match_hash(cookie: &Value, hash: &str) -> Option<Value> {
    let clienttime = now_secs();
    let mid = cookie
        .get("KUGOU_API_MID")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let dfid = cookie
        .get("dfid")
        .and_then(Value::as_str)
        .unwrap_or("-")
        .to_string();

    let mut dm = Map::new();
    dm.insert("appid".to_string(), json!(3116));
    dm.insert("clienttime".to_string(), json!(clienttime));
    dm.insert("clientver".to_string(), json!(11440));
    dm.insert("data".to_string(), json!([{ "hash": hash }]));
    dm.insert("dfid".to_string(), json!(dfid));
    dm.insert(
        "key".to_string(),
        json!(sign_params_key(&clienttime.to_string(), "", "")),
    );
    if !mid.is_empty() {
        dm.insert("mid".to_string(), json!(mid));
    }
    dm.insert("show_privilege".to_string(), json!(0));
    dm.insert("show_author_alias".to_string(), json!(0));
    dm.insert("show_rel_album_audio_info".to_string(), json!(0));
    dm.insert("show_remarks".to_string(), json!(0));

    let opts = RequestOptions::new("/v2/album_audio/audio")
        .base_url("http://kmr.service.kugou.com")
        .post("/v2/album_audio/audio")
        .json_body(Value::Object(dm))
        .encrypt_type("android")
        .cookie(cookie.clone())
        .header("x-router", "kmr.service.kugou.com")
        .header("Content-Type", "application/json");
    let res = create_request(&opts).ok()?;
    let body = res.body.to_json();
    if body.get("status").and_then(Value::as_i64) != Some(1) {
        return None;
    }
    let data = body.get("data")?.as_array()?;
    data.iter().find_map(normalize_match_candidate)
}

/// 取 obj[key] 的非空字符串字段（缺失/空返回 None）。
fn non_empty_str_field<'a>(obj: &'a Value, key: &str) -> Option<&'a str> {
    obj.get(key).and_then(Value::as_str).filter(|s| !s.is_empty())
}

/// 上游 normalizeMatch：candidate 可能是数组（取首个）；
/// audio_id/album_audio_id 转 Number；audio_name 取
/// ori_audio_name || audio_name || songname；三项标识全空视为未匹配。
fn normalize_match_candidate(item: &Value) -> Option<Value> {
    let candidate = if item.is_array() { item.get(0)? } else { item };
    let audio_info = candidate
        .get("audio_info")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let as_i64 = |v: Option<&Value>| -> i64 {
        // 对齐上游 JS `Number(x) || 0`：KMR 偶发把 ID 回成字符串
        match v {
            Some(Value::Number(n)) => n.as_i64().unwrap_or(0),
            Some(Value::String(s)) => s.trim().parse::<i64>().unwrap_or(0),
            _ => 0,
        }
    };
    let as_str = |v: Option<&Value>| -> String {
        v.and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let album_audio_id = as_i64(candidate.get("album_audio_id"));
    let audio_id = as_i64(
        audio_info
            .get("audio_id")
            .or_else(|| candidate.get("audio_id")),
    );
    let hash_std = as_str(audio_info.get("hash").or_else(|| candidate.get("hash")));
    if album_audio_id == 0 && audio_id == 0 && hash_std.is_empty() {
        return None;
    }
    let audio_name = non_empty_str_field(&audio_info, "ori_audio_name")
        .or_else(|| non_empty_str_field(&audio_info, "audio_name"))
        .or_else(|| non_empty_str_field(&audio_info, "songname"))
        .unwrap_or_default()
        .to_string();
    Some(json!({
        "album_audio_id": album_audio_id,
        "audio_id": audio_id,
        "hash_std": hash_std,
        "hash": hash_std,
        "author_name": as_str(
            audio_info.get("author_name").or_else(|| candidate.get("author_name")),
        ),
        "audio_name": audio_name,
        "suffix_audio_name": as_str(audio_info.get("suffix_audio_name")),
        "album_info": audio_info.get("album_info").cloned().unwrap_or(Value::Null),
        "raw": candidate.clone(),
    }))
}

/// JS `Number(s) || s`：能解析为 i64 则转数字（上游要求 number 类型），
/// 否则保留原字符串（对应 JS 中 NaN || 字符串 的兜底）。
fn num_or_keep(s: &str) -> Value {
    s.trim()
        .parse::<i64>()
        .map(|n| json!(n))
        .unwrap_or_else(|_| json!(s))
}

/// user_cloud_del.js → /user/cloud/del（删除云盘音乐，支持单首与批量）。
///
/// 加密流程与 handle_cloud / handle_cloud_upload 一致：
/// dataMap（有 fileids 时按 kv_id+album_audio_id 构造，否则按 hash 数组）
/// → playlistAES 加密为 body；rsa_encrypt2({aes, uid, token}) 为 p；
/// POST mcloudservice.kugou.com/v1/del_files。
pub fn handle_cloud_del(q: &Value, ctx: &Ctx) -> Result<ModuleResponse, ModuleResponse> {
    // userid 保留字符串原值，缺失时用数字 0（与 handle_cloud 一致，RSA 明文逐字节对齐 JS）
    let userid_raw = param_or_cookie_str(q, "userid", "");
    let userid: Value = if userid_raw.is_empty() {
        json!(0)
    } else {
        json!(userid_raw)
    };
    let token = param_or_cookie_str(q, "token", "");
    let mid = c_str(q, "KUGOU_API_MID");
    let clienttime = now_secs();

    // 逗号分隔多值 → 去空字符串数组（兼容 JS 的 fileids/fileid/kv_ids/kv_id 等参数名）
    let split_csv = |key: &[&str]| -> Vec<String> {
        for k in key {
            if let Some(v) = q.get(*k) {
                if let Some(s) = v.as_str() {
                    let items: Vec<String> = s
                        .split(',')
                        .map(|x| x.trim().to_string())
                        .filter(|x| !x.is_empty())
                        .collect();
                    if !items.is_empty() {
                        return items;
                    }
                }
            }
        }
        Vec::new()
    };
    let fileids = split_csv(&["fileids", "fileid", "kv_ids", "kv_id"]);
    let album_audio_ids = split_csv(&["album_audio_ids", "album_audio_id"]);
    let hashes = split_csv(&["hashes", "hash", "filename"]);

    if fileids.is_empty() && hashes.is_empty() {
        return Err(ModuleResponse {
            status: 400,
            body: BodyValue::Json(json!({ "status": 0, "msg": "请传入 fileid、kv_id、hash 或 hashes" })),
            cookie: Vec::new(),
            headers: HashMap::new(),
        });
    }

    // JS `params?.mixid || params?.mix_id` 兜底 album_audio_id
    let mix = q_str(q, "mixid", "");
    let mix_val = if mix.is_empty() { q_str(q, "mix_id", "") } else { mix };
    let fallback_aa = |i: usize| -> Value {
        let v = album_audio_ids
            .get(i)
            .or_else(|| album_audio_ids.first())
            .map(|s| s.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(mix_val.as_str());
        if v.is_empty() {
            json!(0)
        } else {
            num_or_keep(v)
        }
    };

    // 有 fileids 时按 {kv_id, album_audio_id} 构造；否则按 hash 字符串数组
    let dm = if !fileids.is_empty() {
        let data: Vec<Value> = fileids
            .iter()
            .enumerate()
            .map(|(i, id)| {
                json!({
                    "kv_id": num_or_keep(id),
                    "album_audio_id": fallback_aa(i),
                })
            })
            .collect();
        json!({ "data": data })
    } else {
        json!({ "data": hashes })
    };

    let (key, aes_str) = playlist_aes_encrypt(&json_stringify(&dm));
    let p = rsa_encrypt2_with_key(ctx.identity.rsa_public_key(), &json_stringify(&json!({ "aes": key, "uid": userid, "token": token })))
        .to_uppercase();

    let mut pm: Map<String, Value> = Map::new();
    pm.insert("clienttime".to_string(), json!(clienttime));
    if !mid.is_empty() {
        pm.insert("mid".to_string(), json!(mid));
    }
    pm.insert(
        "key".to_string(),
        json!(sign_params_key_for(ctx.identity, &clienttime.to_string(), "", "")),
    );
    pm.insert("clientver".to_string(), json!(ctx.identity.clientver()));
    pm.insert("appid".to_string(), json!(ctx.identity.appid()));
    pm.insert("p".to_string(), json!(p));

    let opts = RequestOptions::new("/v1/del_files")
        .base_url("https://mcloudservice.kugou.com")
        .post("/v1/del_files")
        .params(Value::Object(pm.clone()))
        .bytes_body(base64_decode(&aes_str))
        .encrypt_type("android")
        .cookie(q_cookie(q))
        .response_type("arraybuffer")
        .clear_default_params(true)
        .not_signature(true);
    let res = ctx.send(&opts)?;

    // 尝试解密响应；解密结果为非 JSON（乱码字符串）时回退明文 JSON，与 JS 版一致
    let body = if res.status == 200 {
        let dec = playlist_aes_decrypt(&key, &res.body.to_base64());
        match dec {
            Value::String(_) => res.body.to_json(),
            other => other,
        }
    } else {
        res.body.to_json()
    };

    Ok(ModuleResponse {
        status: res.status,
        body: BodyValue::Json(body),
        cookie: res.cookie,
        headers: res.headers,
    })
}

/// user_detail.js → /user/detail（获取用户信息）。
pub fn handle_detail(q: &Value, ctx: &Ctx) -> Result<ModuleResponse, ModuleResponse> {
    let token = param_or_cookie_str(q, "token", "");
    let userid = param_or_cookie_str(q, "userid", "0")
        .trim()
        .parse::<i64>()
        .unwrap_or(0);
    let clienttime = now_secs();
    let pk = rsa_pk_upper(&json!({ "token": token, "clienttime": clienttime }), ctx.identity);
    let dm = json!({
        "visit_time": clienttime,
        "usertype": 1,
        "p": pk,
        "userid": userid,
    });
    forward(
        q, ctx, "POST", "/v3/get_my_info", None,
        Some(json!({ "plat": 1 })), Some(dm), "android", &[("x-router", "usercenter.kugou.com")], false, false,
    )
}

// ==================== user_update.js / user_update_avatar.js ====================
//
// 修改个人资料不走 gateway 网关，用 user 服务的独立鉴权：
//   - 不需要 signature 签名，改用 body 里的 key + p 两个字段
//   - key = signParamsKey(clienttime)（概念版 appid/clientver）
//   - p   = RSA/ECB/NOPADDING(JSON.stringify({clienttime, token})) 的大写 hex
//           （注意字段序 clienttime 在前，与 JS JSON.stringify 一致）
// 所有参数都在 POST body 中，query 为空；中文直接 UTF-8。

/// JS `params?.body?.x || params?.x`：JSON body 落在 q["body"]，query 次之。
fn update_body_or_param(q: &Value, key: &str) -> Option<Value> {
    if let Some(b) = q.get("body") {
        if let Some(v) = b.get(key) {
            if !v.is_null() {
                return Some(v.clone());
            }
        }
    }
    match q.get(key) {
        Some(v) if !v.is_null() => Some(v.clone()),
        _ => None,
    }
}

/// /v1/update_userinfo 的公共实现。`photo` 非空时覆盖 body 里的 photo 字段
/// （头像上传第二步写入图床文件名用）。
fn user_update_core(
    q: &Value,
    ctx: &Ctx,
    photo: Option<&str>,
) -> Result<ModuleResponse, ModuleResponse> {
    use super::comment_send::bad_request;

    // signature / tags / birthday 允许传空串来清空；其余字段的空值会被忽略
    const NULLABLE_FIELDS: [&str; 3] = ["signature", "tags", "birthday"];
    const FIELDS: [&str; 9] = [
        "nickname",
        "sex",
        "birthday",
        "photo",
        "province",
        "city",
        "memo",
        "signature",
        "tags",
    ];

    let mut data = Map::new();
    for key in FIELDS {
        let val = if key == "photo" {
            photo.map(|p| json!(p)).or_else(|| update_body_or_param(q, key))
        } else {
            update_body_or_param(q, key)
        };
        let Some(val) = val else { continue };
        // JS `${val}`：数字 1 → "1"，布尔 true → "true"；字符串原样
        let s = match &val {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        if s.is_empty() && !NULLABLE_FIELDS.contains(&key) {
            continue;
        }
        data.insert(key.to_string(), json!(s));
    }

    if data.is_empty() {
        return Err(bad_request("至少需要提供一个待修改字段"));
    }

    let token = param_or_cookie_str(q, "token", "");
    let userid = param_or_cookie_str(q, "userid", "0")
        .trim()
        .parse::<i64>()
        .unwrap_or(0);
    let mid = c_str(q, "KUGOU_API_MID");
    let clienttime = now_secs();
    let key = sign_params_key_for(ctx.identity, &clienttime.to_string(), "", "");
    let p = rsa_pk_upper(&json!({ "clienttime": clienttime, "token": token }), ctx.identity);

    // JS config.json 的 appid/clientver 是数字，JSON.stringify 后不带引号
    let appid_num: i64 = ctx.identity.appid_num();
    let dm = json!({
        "clienttime": clienttime,
        "appid": appid_num,
        "clientver": ctx.identity.clientver_num(),
        "mid": mid,
        "uuid": "-",
        "userid": userid,
        "key": key,
        "p": p,
        "data": Value::Object(data),
    });

    forward(
        q, ctx, "POST", "/v1/update_userinfo",
        Some("http://update.user.kugou.com"),
        None, Some(dm), "android", &[], true, true,
    )
}

/// user_update.js → /user/update（修改个人资料：昵称/性别/生日/签名/地区等）。
pub fn handle_update(q: &Value, ctx: &Ctx) -> Result<ModuleResponse, ModuleResponse> {
    user_update_core(q, ctx, None)
}

/// 图床防盗链 token：md5(北京时间 yyyyMMdd + 固定盐)，小写 hex。
/// JS 版取设备本地日期；上游为中国服务器，这里固定按北京时间（UTC+8）计算。
/// playlist.rs 的歌单封面上传校验值同盐，故 pub(crate)。
pub(crate) const UPLOAD_SALT: &str = "hewry678WEK23D";

/// Howard Hinnant 的 civil_from_days：天数 → (年, 月, 日)。
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// 北京时间 yyyyMMdd。playlist.rs 的封面上传校验值与图床上传同一口径，故 pub(crate)。
pub(crate) fn beijing_ymd() -> String {
    let secs = now_secs() + 8 * 3600;
    let (y, m, d) = civil_from_days(secs.div_euclid(86400));
    format!("{y:04}{m:02}{d:02}")
}

/// 严格 base64 校验（JS Buffer.from 对非法字符静默忽略，必须先验再解码）：
/// 仅 [A-Za-z0-9+/]，末尾至多 2 个 '='，长度为 4 的倍数。
fn is_strict_base64(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.is_empty() || !bytes.len().is_multiple_of(4) {
        return false;
    }
    let mut padding = 0usize;
    for (i, &b) in bytes.iter().enumerate() {
        let ok = b.is_ascii_alphanumeric() || b == b'+' || b == b'/';
        if b == b'=' {
            // '=' 只允许出现在末尾，至多 2 个
            let from_end = bytes.len() - i;
            if from_end > 2 {
                return false;
            }
            padding += 1;
        } else if !ok {
            return false;
        }
    }
    // "XX==" 合法（2 数据字符），"X===" 不可能走到这里（长度限制已挡）
    padding <= 2 && bytes.len() >= 4
}

/// magic bytes 判定图片类型：返回对应 MIME（JPEG/PNG/GIF/BMP/WEBP）。
/// playlist.rs 的歌单封面上传做同一判定，故 pub(crate)（只认扩展名不够）。
pub(crate) fn image_mime(buf: &[u8]) -> Option<&'static str> {
    if buf.len() < 4 {
        return None;
    }
    if buf[0] == 0xff && buf[1] == 0xd8 {
        return Some("image/jpeg");
    }
    if buf[0] == 0x89 && buf[1] == 0x50 && buf[2] == 0x4e && buf[3] == 0x47 {
        return Some("image/png");
    }
    if buf[0] == 0x47 && buf[1] == 0x49 && buf[2] == 0x46 {
        return Some("image/gif");
    }
    if buf[0] == 0x42 && buf[1] == 0x4d {
        return Some("image/bmp");
    }
    if buf.starts_with(b"RIFF") && buf.len() >= 12 && &buf[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    None
}

/// user_update_avatar.js → /user/update/avatar（修改头像，两步流程）。
///
/// 第 1 步 multipart 上传图床 imgphp.kugou.com 拿 FileName；
/// 第 2 步复用 user_update_core 把文件名写进 photo 字段落库，
/// 响应追加 photo / pic（http://c1.kgimg.com/v2/kugouicon/<FileName>）。
pub fn handle_update_avatar(q: &Value, ctx: &Ctx) -> Result<ModuleResponse, ModuleResponse> {
    use super::comment_send::bad_request;

    const IMG_ERR: &str =
        "图片数据无效（imgFile 需为 base64 / dataURL，且为 JPEG/PNG/GIF/BMP/WEBP 格式）";

    let img = update_body_or_param(q, "imgFile")
        .or_else(|| update_body_or_param(q, "img"))
        .or_else(|| update_body_or_param(q, "file"));
    let Some(Value::String(raw)) = img else {
        return Err(bad_request(IMG_ERR));
    };
    if raw.is_empty() {
        return Err(bad_request(IMG_ERR));
    }

    // 剥 dataURL 前缀与空白后严格校验
    let base64_str = match raw.find(',') {
        Some(idx) if raw.starts_with("data:") => raw[idx + 1..].to_string(),
        _ => raw.clone(),
    };
    let base64_str: String = base64_str.chars().filter(|c| !c.is_whitespace()).collect();
    if !is_strict_base64(&base64_str) {
        return Err(bad_request(IMG_ERR));
    }
    // base64_decode 对非法输入返回空 Vec（严格校验已挡住，双保险）
    let image = base64_decode(&base64_str);
    if image.is_empty() {
        return Err(bad_request(IMG_ERR));
    }
    let Some(mime) = image_mime(&image) else {
        return Err(bad_request(IMG_ERR));
    };

    let filename = match update_body_or_param(q, "filename") {
        Some(Value::String(s)) if !s.is_empty() => s.replace('"', "_"),
        Some(v) => v.to_string().replace('"', "_"),
        _ => "avatar.jpg".to_string(),
    };

    // 第 1 步：multipart 上传图床
    let boundary = "----MD3MusicAvatarBoundary9f2c8a7e5b3d";
    let upload_token = crypto_md5_str(&format!("{}{}", beijing_ymd(), UPLOAD_SALT));
    let mut body: Vec<u8> = Vec::with_capacity(image.len() + 512);
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(b"Content-Disposition: form-data; name=\"type\"\r\n\r\nkugouicon\r\n");
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(b"Content-Disposition: form-data; name=\"md5\"\r\n\r\n");
    body.extend_from_slice(upload_token.as_bytes());
    body.extend_from_slice(b"\r\n");
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(
        format!("Content-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\n")
            .as_bytes(),
    );
    body.extend_from_slice(format!("Content-Type: {mime}\r\n\r\n").as_bytes());
    body.extend_from_slice(&image);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

    let mut headers = HashMap::new();
    headers.insert(
        "Content-Type".to_string(),
        format!("multipart/form-data; boundary={boundary}"),
    );
    let up = raw_request(
        "POST",
        "http://imgphp.kugou.com/imageupload/post.php",
        &json!({}),
        BodyData::Bytes(body),
        &headers,
    )?;
    let up_body = up.body.to_json();
    let file_name = up_body
        .get("FileName")
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
        .map(|v| match v {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        })
        .unwrap_or_default();
    let is_success = match up_body.get("IsSuccess") {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
        Some(Value::String(s)) => s == "true" || s == "1",
        _ => false,
    };
    if !is_success || file_name.is_empty() {
        let msg = up_body
            .get("Message")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .map(|v| match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            })
            .unwrap_or_else(|| "图床上传失败".to_string());
        return Err(ModuleResponse {
            status: 502,
            body: BodyValue::Json(json!({ "status": 0, "msg": msg })),
            cookie: Vec::new(),
            headers: HashMap::new(),
        });
    }

    // 第 2 步：把图床文件名写进 photo 字段落库
    let mut result = user_update_core(q, ctx, Some(&file_name))?;
    if let BodyValue::Json(ref mut v) = result.body {
        if let Some(obj) = v.as_object_mut() {
            obj.insert("photo".to_string(), json!(file_name));
            obj.insert(
                "pic".to_string(),
                json!(format!("http://c1.kgimg.com/v2/kugouicon/{file_name}")),
            );
        }
    }
    Ok(result)
}

// 保留旧调用的默认行为；收藏页完整同步时才显式传入分页参数。
fn apply_follow_pagination(q: &Value, dm: &mut Value) {
    if q.get("page").is_some() {
        dm["page"] = json!(q_num(q, "page", 1));
    }
    if q.get("pagesize").is_some() {
        dm["pagesize"] = json!(q_num(q, "pagesize", 100));
    }
}

/// user_follow.js → /user/follow（获取用户关注的歌手）。
pub fn handle_follow(q: &Value, ctx: &Ctx) -> Result<ModuleResponse, ModuleResponse> {
    let token = param_or_cookie_str(q, "token", "");
    let userid = param_or_cookie_str(q, "userid", "0");
    let clienttime = now_secs();
    let mut dm = json!({
        "merge": 2,
        "need_iden_type": 1,
        "ext_params": "k_pic,jumptype,singerid,score",
        "userid": userid,
        "type": 0,
        "id_type": 0,
        "p": rsa_pk_upper(&json!({ "clienttime": clienttime, "token": token }), ctx.identity),
    });
    apply_follow_pagination(q, &mut dm);
    forward(
        q, ctx, "POST", "/v4/follow_list", None,
        Some(json!({ "plat": 1 })), Some(dm), "android", &[("x-router", "relationuser.kugou.com")], false, false,
    )
}

/// user_follow_message.js → /user/follow/message（关注歌手的消息）。
pub fn handle_follow_message(q: &Value, ctx: &Ctx) -> Result<ModuleResponse, ModuleResponse> {
    let userid = param_or_cookie_str(q, "userid", "0");
    let id = q_str(q, "id", "");
    let pm = json!({
        "filter": 1,
        "maxid": 0,
        "pagesize": q_num(q, "pagesize", 30),
        "tag": format!("chat:{}_{}", userid, id),
    });
    forward(
        q, ctx, "GET", "/msg.mobile/v3/msgtag/history", None,
        Some(pm), None, "android", &[], false, false,
    )
}

/// user_history.js → /user/history（用户听歌排行）。
pub fn handle_history(q: &Value, ctx: &Ctx) -> Result<ModuleResponse, ModuleResponse> {
    // ⚠️ 必须显式标注 `i64`（与 playlist.rs 各处一致）。
    //
    // 原写法 `.parse().unwrap_or(0)` 把类型交给 `json!` 反推，实际编译成
    // `parse::<i32>()`；而酷狗 userid 是**十位数**（如 2489811067），
    // 超过 i32::MAX(2147483647) ⇒ 解析失败 ⇒ `unwrap_or(0)` 静默置 0。
    // 上游收到 userid=0 自然回 20017（登录已过期），表现为
    // 「登录态正常、其他接口能用，唯独播放历史加载失败」。
    //
    // 凭据本身没问题：同 token 的 /user/grade/info 走`let userid: i64` 正常返回，
    // 官方 App 也能读到该账号的历史。playlist.rs 早已修过同类问题
    // （userid 常量 OVERFLOW_LIMIT_T32），此处是遗漏的同一类。
    let userid_str = param_or_cookie_str(q, "userid", "0");
    let userid: i64 = userid_str.trim().parse().unwrap_or(0);
    let token = param_or_cookie_str(q, "token", "");
    let mut dm: Map<String, Value> = Map::new();
    dm.insert("token".to_string(), json!(token));
    dm.insert("userid".to_string(), json!(userid));
    dm.insert("source_classify".to_string(), json!("app"));
    dm.insert("to_subdivide_sr".to_string(), json!(1));
    if let Some(v) = q.get("bp") {
        if !v.is_null() {
            dm.insert("bp".to_string(), v.clone());
        }
    }
    forward(
        q, ctx, "POST", "/playhistory/v1/get_songs", None, None,
        Some(Value::Object(dm)), "android", &[], false, false,
    )
}

/// user_listen.js → /user/listen（用户听歌列表）。
pub fn handle_listen(q: &Value, ctx: &Ctx) -> Result<ModuleResponse, ModuleResponse> {
    let token = param_or_cookie_str(q, "token", "");
    let userid = param_or_cookie_str(q, "userid", "0");
    let clienttime = now_secs();
    let p = rsa_pk_upper(&json!({ "clienttime": clienttime, "token": token }), ctx.identity);
    let dm = json!({
        "t_userid": userid,
        "userid": userid,
        "list_type": q_num(q, "type", 0),
        "area_code": 1,
        "cover": 2,
        "p": p,
    });
    forward(
        q, ctx, "POST", "/v2/get_list", Some("https://listenservice.kugou.com"),
        Some(json!({ "clienttime": clienttime, "plat": 0 })), Some(dm), "android", &[], false, false,
    )
}

/// user_playlist.js → /user/playlist（获取用户歌单）。
pub fn handle_playlist(q: &Value, ctx: &Ctx) -> Result<ModuleResponse, ModuleResponse> {
    let userid = cookie_or_param_str(q, "userid", "0");
    let token = cookie_or_param_str(q, "token", "");
    let dm = json!({
        "userid": userid,
        "token": token,
        "total_ver": 979,
        "type": q_num(q, "type", 2),
        "page": q_num(q, "page", 1),
        "pagesize": q_num(q, "pagesize", 30),
    });
    forward(
        q, ctx, "post", "/v7/get_all_list", None,
        Some(json!({ "plat": 1, "userid": userid.trim().parse::<i64>().unwrap_or(0), "token": token })),
        Some(dm), "android", &[("x-router", "cloudlist.service.kugou.com")], false, false,
    )
}

/// user_video_collect.js → /user/video/collect（收藏的视频）。
pub fn handle_video_collect(q: &Value, ctx: &Ctx) -> Result<ModuleResponse, ModuleResponse> {
    let userid = param_or_cookie_str(q, "userid", "0");
    let token = param_or_cookie_str(q, "token", "");
    let dm = json!({
        "userid": userid,
        "token": token,
        "page": q_num(q, "page", 1),
        "pagesize": q_num(q, "pagesize", 30),
    });
    forward(
        q, ctx, "POST", "/collectservice/v2/collect_list_mixvideo", None,
        Some(json!({ "plat": 1 })), Some(dm), "android", &[], false, false,
    )
}

/// user_video_love.js → /user/video/love（点赞的视频）。
pub fn handle_video_love(q: &Value, ctx: &Ctx) -> Result<ModuleResponse, ModuleResponse> {
    let userid = param_or_cookie_str(q, "userid", "0");
    let pm = json!({
        "kugouid": userid,
        "pagesize": q_num(q, "pagesize", 30),
        "load_video_info": 1,
        "p": 1,
        "plat": 1,
    });
    forward(
        q, ctx, "get", "/m.comment.service/v1/get_user_like_video", None,
        Some(pm), None, "android", &[], false, false,
    )
}

/// 联合 VIP 主查询参数（仅概念版 lite 主链路使用）：固定 `busi_type=concept`。
fn union_vip_params(q: &Value, identity: Platform) -> Value {
    let busi_type = match identity {
        Platform::Lite => "concept".to_string(),
        Platform::Standard => q_str(q, "busi_type", "concept"),
    };
    json!({ "busi_type": busi_type })
}

fn union_vip_options(q: &Value, ctx: &Ctx) -> RequestOptions {
    RequestOptions::new("/v1/get_union_vip")
        .get("/v1/get_union_vip")
        .base_url("https://kugouvip.kugou.com")
        .params(union_vip_params(q, ctx.identity))
        .encrypt_type("android")
        .cookie(q_cookie(q))
        .identity(ctx.identity)
}

/// 标准版官方 VIP 查询参数（Player 22.0.0 `useraccount/protocol/m$b` V3/V2 GET 分支实证）。
///
/// - `clientappid` 复用 `appid`（1005）；`clienttoken` 取 token；`kugouid` 为账号 ID；
/// - `infotype` 默认取官方 `f0.b = 1`（允许调用方显式传 `infotype` 覆盖）；
/// - `level_flag/tone_flag/tone_packet/nameplate_flag/fancy_flag` 官方 V3/V2 分支均为 1。
/// 签名由请求层 `create_request` 按 `ctx.identity`（标准版盐 `OIlwieks...`）统一计算，
/// 拼入最终发送的全部 query 参数，与官方 `ParamGenerator.C0("", "")` 一致。
fn standard_vip_query_params(q: &Value, identity: Platform) -> Value {
    let userid: i64 = param_or_cookie_str(q, "userid", "0").trim().parse::<i64>().unwrap_or(0);
    let token = param_or_cookie_str(q, "token", "");
    json!({
        "kugouid": userid,
        "clientappid": identity.appid_num(),
        "clienttoken": token,
        "clientver": identity.clientver_num(),
        "infotype": q_num(q, "infotype", 1),
        "level_flag": 1,
        "tone_flag": 1,
        "tone_packet": 1,
        "nameplate_flag": 1,
        "fancy_flag": 1,
    })
}

/// 标准版官方主用 VIP V3 查询：`GET https://gateway.kugou.com/vipos/v1/vip_info/detail/query`。
/// 依据 Player 22.0.0 配置 `listen.vip.user.vipinfo_v3`（`VipConfigKeys.vz1`）与 `m$b.getUrl()`；
/// 默认灰度 `listen.switchparam.vip_config` 未含 `disableUseVipInfoV3`，故官方默认启用 V3。
fn standard_vip_v3_options(q: &Value, ctx: &Ctx) -> RequestOptions {
    RequestOptions::new("/vipos/v1/vip_info/detail/query")
        .get("/vipos/v1/vip_info/detail/query")
        .base_url("https://gateway.kugou.com")
        .params(standard_vip_query_params(q, ctx.identity))
        .encrypt_type("android")
        .cookie(q_cookie(q))
        .header("KG-TID", "524")
        .identity(ctx.identity)
}

/// 标准版官方 VIP V2 后备：`GET https://gateway.kugou.com/vip/user/vipinfoV2`。
/// 依据 Player 22.0.0 `CommonConfigKeys.w21`（`listen.vip8.user.vipinfo_v2` 默认值）。
fn standard_vip_v2_options(q: &Value, ctx: &Ctx) -> RequestOptions {
    RequestOptions::new("/vip/user/vipinfoV2")
        .get("/vip/user/vipinfoV2")
        .base_url("https://gateway.kugou.com")
        .params(standard_vip_query_params(q, ctx.identity))
        .encrypt_type("android")
        .cookie(q_cookie(q))
        .header("KG-TID", "524")
        .identity(ctx.identity)
}

/// user_vip_detail.js → /user/vip/detail（联合 VIP 信息）。
///
/// 内部主查询链路按身份分流（静态逆向 Player 22.0.0 后修正）：
/// - `lite`：保持 `GET https://kugouvip.kugou.com/v1/get_union_vip?busi_type=concept` 不变。
/// - `standard`：官方 App 22.0.0 全包无 `get_union_vip`/`concept` 调用，主链路改为官方默认的
///   `vipos/v1/vip_info/detail/query`（V3），V3 返回非成功对象时再用 `vip/user/vipinfoV2`（V2）
///   作为主响应数据源；若 `svip_level`/`svip_score` 仍缺失或为 0，依次用 `/v3/get_my_info`
///   （`/user/detail`）与 `/v2/get_my_userinfo`（`/user/info`）补齐 summary（不改写原始字段）。
///
/// 原始上游字段（含 `vip_type`/`user_type`/`svip_level`/`svip_score`/`busi_vip[]`/`su_vip_*`）
/// 全部原样保留，不伪造 `vip_level`；仅在 `data.membership_summary` 注入按 `ctx.identity`
/// 计算的规范化块。summary 的字段读取兼容 `data` 顶层与 `data.vipinfo` 嵌套对象。
pub fn handle_vip_detail(q: &Value, ctx: &Ctx) -> Result<ModuleResponse, ModuleResponse> {
    vip_detail_core(ctx, |kind| match kind {
        VipUpstream::UnionVip => ctx.send(&union_vip_options(q, ctx)),
        VipUpstream::StandardVipV3 => ctx.send(&standard_vip_v3_options(q, ctx)),
        VipUpstream::StandardVipV2 => ctx.send(&standard_vip_v2_options(q, ctx)),
        VipUpstream::UserDetail => handle_detail(q, ctx),
        VipUpstream::UserInfo => handle_user_info(q, ctx),
    })
}

/// 标准版官方 `get_my_userinfo` V2 请求（Player 22.0.0 `GetUserInfoProtocol` 实证）。
///
/// - `POST https://relationuser.kugou.com/v2/get_my_userinfo`（配置 `r21` =
///   `listen.relation.url.get_my_userinfo_v2` 默认 HTTPS 域名；硬编码 fallback 为
///   `http://relation.user.kugou.com/v2/get_my_userinfo`）；
/// - query：`W()` 基础参数（`clienttime` **秒**、`mid`、`dfid`、`uuid`、`appid`、`clientver`）+
///   `plat=1` + `signature = MD5(appkey + sorted_kv(query) + bodyJson + appkey)`（由请求层统一计算）；
/// - body（`application/json`）：`{"userid": <long>, "p": rsaUpper({"clienttime": ct秒, "token"}), "source": 0}`，
///   其中 `p` 内 `clienttime` 与 query 的 `clienttime` 使用同一个秒级时间戳（`r5.j1(query.clienttime)`）。
pub fn user_info_standard_v2_options(q: &Value, ctx: &Ctx) -> RequestOptions {
    let token = param_or_cookie_str(q, "token", "");
    let userid: i64 = param_or_cookie_str(q, "userid", "0").trim().parse::<i64>().unwrap_or(0);
    let clienttime = now_secs();
    let p = rsa_pk_upper(&json!({ "clienttime": clienttime, "token": token }), ctx.identity);
    let mut params = json!({
        "plat": 1,
        "clienttime": clienttime,
    });
    let uuid = q_str(q, "uuid", "");
    if !uuid.is_empty() {
        params["uuid"] = json!(uuid);
    }
    let dm = json!({
        "userid": userid,
        "p": p,
        "source": 0,
    });
    RequestOptions::new("/v2/get_my_userinfo")
        .post("/v2/get_my_userinfo")
        .base_url("https://relationuser.kugou.com")
        .params(params)
        .json_body(dm)
        .encrypt_type("android")
        .cookie(q_cookie(q))
        .identity(ctx.identity)
}

/// 获取当前账号详细信息（含 `svip_level`/`svip_score`）→ /user/info。
///
/// - `standard`：走官方 Player 22.0.0 `GetUserInfoProtocol` 默认的
///   `POST https://relationuser.kugou.com/v2/get_my_userinfo`（query 带 `plat=1` 和基于 body 的
///   Android 签名，body 仅 `userid`/`p`/`source=0`，`p` 用与 query 一致的秒级 `clienttime`）。
/// - `lite`：保持上游 MakcRe/KuGouMusicApi `module/user_info.js`（PR #252）原行为不变：
///   `POST http://relation.user.kugou.com/v1/get_my_userinfo`，`p` 为
///   RSA `{clienttime(ms), token}` 大写 hex，`key = signParamsKey(clienttime)`。
pub fn handle_user_info(q: &Value, ctx: &Ctx) -> Result<ModuleResponse, ModuleResponse> {
    if ctx.identity == Platform::Standard {
        return ctx.send(&user_info_standard_v2_options(q, ctx));
    }
    let token = param_or_cookie_str(q, "token", "");
    let userid: i64 = param_or_cookie_str(q, "userid", "0").trim().parse::<i64>().unwrap_or(0);
    let clienttime = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_else(|_| now_secs() * 1000);
    let mid = {
        let m = q_str(q, "mid", "");
        if !m.is_empty() {
            m
        } else {
            let cm = c_str(q, "mid");
            if !cm.is_empty() { cm } else { c_str(q, "KUGOU_API_MID") }
        }
    };
    let p = rsa_pk_upper(&json!({ "clienttime": clienttime, "token": token }), ctx.identity);
    let key = sign_params_key_for(ctx.identity, &clienttime.to_string(), "", "");
    let dm = json!({
        "p": p,
        "appid": ctx.identity.appid(),
        "mid": mid,
        "clientver": ctx.identity.clientver(),
        "source": 0,
        "clienttime": clienttime,
        "uuid": "-",
        "userid": userid,
        "key": key,
    });
    forward(
        q, ctx, "POST", "/v1/get_my_userinfo", Some("http://relation.user.kugou.com"),
        None, Some(dm), "android", &[("Host", "relation.user.kugou.com")], false, false,
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VipUpstream {
    /// 概念版 lite 联合会员查询 `/v1/get_union_vip?busi_type=concept`。
    UnionVip,
    /// 标准版官方主用 `/vipos/v1/vip_info/detail/query`。
    StandardVipV3,
    /// 标准版官方 V2 主链路回退 `/vip/user/vipinfoV2`。
    StandardVipV2,
    UserDetail,
    UserInfo,
}

fn vip_int(v: &Value, key: &str) -> Option<i64> {
    match v.get(key) {
        Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_u64().and_then(|u| i64::try_from(u).ok())),
        Some(Value::String(s)) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

fn vip_positive_int(v: &Value, key: &str) -> Option<i64> {
    vip_int(v, key).filter(|n| *n > 0)
}

fn vip_upstream_ok(body: &Value) -> bool {
    match body.get("status") {
        None | Some(Value::Null) => true,
        _ => vip_int(body, "status") == Some(1),
    }
}

/// 从上游响应中提取可用于后备计算的 `data` 对象；失败或非成功业务码返回 None。
fn vip_fallback_data(res: Result<ModuleResponse, ModuleResponse>) -> Option<Value> {
    let res = res.ok()?;
    if res.status != 200 {
        return None;
    }
    let body = res.body.to_json();
    if !vip_upstream_ok(&body) {
        return None;
    }
    body.get("data").filter(|d| d.is_object()).cloned()
}

struct EffectiveVipFields {
    user_type: Option<i64>,
    vip_type: Option<i64>,
    m_type: Option<i64>,
    is_vip: Option<i64>,
    svip_level: Option<i64>,
    svip_score: Option<i64>,
    /// 命中 `svip_level` 的完整来源字段路径（如 `svip_level`、`vipinfo.svip_level`、`user_detail.svip_level`）。
    level_source: Option<String>,
    concept_svip: bool,
    concept_tvip: bool,
}

fn concept_product_active(primary: &Value, product: &str) -> bool {
    primary
        .get("busi_vip")
        .and_then(Value::as_array)
        .map(|items| {
            items.iter().any(|p| {
                p.get("product_type").and_then(Value::as_str) == Some(product)
                    && vip_int(p, "is_vip") == Some(1)
            })
        })
        .unwrap_or(false)
}

/// 官方 Player 22.0.0 解析器存在两种结构：
/// - `m$c`/`t$b`（`vip_info/detail/query` 与 `/v3/get_my_info`）经 `gr3/m0.e0` 直接从 `data` 读
///   `svip_level`/`svip_score` 和 `user_type`；
/// - `g0`/`LoginHistoryUserManager` 从 `data.vipinfo` 读 `user_type`/`vip_type`，部分登录/资料接口
///   `vipinfo` 内也嵌套 `svip_level`/`svip_score`。
/// 因此每个来源按 `对象本身 -> 对象.vipinfo` 顺序查找（顶层优先，嵌套补充）。
fn positive_field_in(d: &Value, key: &str) -> Option<i64> {
    vip_positive_int(d, key).or_else(|| d.get("vipinfo").and_then(|v| vip_positive_int(v, key)))
}

fn effective_vip_fields(
    primary: &Value,
    fallbacks: &[(&'static str, Value)],
) -> EffectiveVipFields {
    // (level_source 前缀, JSON 对象引用)
    let mut sources: Vec<(String, &Value)> = vec![(String::new(), primary)];
    if let Some(v) = primary.get("vipinfo").filter(|v| v.is_object()) {
        sources.push(("vipinfo.".to_string(), v));
    }
    for (label, data) in fallbacks {
        sources.push((format!("{label}."), data));
        if let Some(v) = data.get("vipinfo").filter(|v| v.is_object()) {
            sources.push((format!("{label}.vipinfo."), v));
        }
    }
    let first_nonzero = |key: &str| -> Option<i64> {
        sources
            .iter()
            .filter_map(|(_, d)| vip_int(d, key))
            .find(|v| *v != 0)
            .or_else(|| sources.iter().filter_map(|(_, d)| vip_int(d, key)).next())
    };
    let level_hit = sources
        .iter()
        .find_map(|(prefix, d)| vip_positive_int(d, "svip_level").map(|lv| (lv, prefix.clone())));
    let (svip_level, level_source) = match level_hit {
        Some((lv, prefix)) => (Some(lv), Some(format!("{prefix}svip_level"))),
        None => (None, None),
    };
    EffectiveVipFields {
        user_type: first_nonzero("user_type"),
        vip_type: first_nonzero("vip_type"),
        m_type: first_nonzero("m_type"),
        is_vip: first_nonzero("is_vip"),
        svip_level,
        svip_score: sources.iter().find_map(|(_, d)| vip_positive_int(d, "svip_score")),
        level_source,
        concept_svip: concept_product_active(primary, "svip"),
        concept_tvip: concept_product_active(primary, "tvip"),
    }
}

/// 构造规范化会员摘要。只输出语义数据，不输出 “VIP N” 展示文案：
/// - `vip_type` 是类型码而非等级（`vip_type=6` 为超级 VIP 类型码，绝不作为 level=6）；
/// - 超级 VIP（`suvip`）：官方 `user_type & 16 != 0`（`b2.h`/`b2.m`，日志标记 `superSVIP`，
///   官方 V22 角标绘制为皇冠 `SVIP` + `svip_level`）或 `vip_type == 6`（`gn5/o.e` 单独判定的类型码）；
/// - 普通会员（`vip`）：`vip_type in 1..=4`（`gn5/o.d`/`gn5/n.b` 普通 VIP 分支，**不含 `vip_type=5`**
///   ——官方 `gn5/o.f` 与 `vh3/a` 均排除 5），或 `m_type in 1..=4`，或 `is_vip == 1`，
///   或 `user_type & 8 != 0`（`b2.f` sVIP）；概念版额外允许 `busi_vip` 的 concept svip/tvip；
/// - 标准版不用概念版 `busi_vip[]` 判定主站会员状态；
/// - `level` 仅取正数 `svip_level`（非会员、0 或缺失时为 null，`level_source` 同步为 null）；
/// - `growth_score` 仅取正数 `svip_score`，缺失或为 0 时为 null。
fn build_membership_summary(
    identity: Platform,
    primary: &Value,
    fallbacks: &[(&'static str, Value)],
) -> Value {
    let f = effective_vip_fields(primary, fallbacks);
    let super_flag = f.user_type.map(|u| u >= 0 && (u & 16) != 0).unwrap_or(false);
    let suvip = super_flag || f.vip_type == Some(6);
    let regular_vip = f.vip_type.map(|t| (1..=4).contains(&t)).unwrap_or(false)
        || f.m_type.map(|t| (1..=4).contains(&t)).unwrap_or(false)
        || f.is_vip == Some(1)
        || f.user_type.map(|u| u >= 0 && (u & 8) != 0).unwrap_or(false);

    let (is_member, member_type) = match identity {
        Platform::Standard => {
            if suvip {
                (true, "suvip")
            } else if regular_vip {
                (true, "vip")
            } else {
                // standard 不用 busi_vip[]（concept tvip/svip）判定主站会员状态
                (false, "none")
            }
        }
        Platform::Lite => {
            if suvip {
                (true, "suvip")
            } else if regular_vip || f.concept_svip || f.concept_tvip {
                (true, "vip")
            } else {
                (false, "none")
            }
        }
    };

    let (level, level_source) = match (is_member, f.svip_level, f.level_source) {
        (true, Some(lv), Some(src)) if lv > 0 => (json!(lv), json!(src)),
        _ => (Value::Null, Value::Null),
    };
    let growth_score = f.svip_score.map(|s| json!(s)).unwrap_or(Value::Null);

    json!({
        "identity": identity.as_str(),
        "is_member": is_member,
        "member_type": member_type,
        "level": level,
        "growth_score": growth_score,
        "level_source": level_source,
    })
}

/// 主查询响应是否可作为标准版 VIP 数据对象：HTTP 200、业务 `status` 成功且 `data` 为 JSON 对象。
/// 跨主响应、`vipinfo` 嵌套与后备数据源查找 `vip_assets_expand_info`（官方 `SVIPAssetsExtInfo` 来源）。
/// 返回值保留原始形态（JSON 对象或 JSON 字符串均可由 `quality::parse_user_right_type` 解析）。
fn vip_assets_expand_in(primary: &Value, fallbacks: &[(&'static str, Value)]) -> Option<Value> {
    let mut sources: Vec<&Value> = vec![primary];
    if let Some(v) = primary.get("vipinfo").filter(|v| v.is_object()) {
        sources.push(v);
    }
    for (_, data) in fallbacks {
        sources.push(data);
        if let Some(v) = data.get("vipinfo").filter(|v| v.is_object()) {
            sources.push(v);
        }
    }
    for src in sources {
        if let Some(v) = src.get("vip_assets_expand_info") {
            if v.is_object() || v.is_string() {
                return Some(v.clone());
            }
        }
    }
    None
}

fn primary_usable(r: &ModuleResponse) -> bool {
    if r.status != 200 {
        return false;
    }
    let b = r.body.to_json();
    vip_upstream_ok(&b) && b.get("data").map(Value::is_object).unwrap_or(false)
}

fn vip_detail_core<F>(ctx: &Ctx, mut fetch: F) -> Result<ModuleResponse, ModuleResponse>
where
    F: FnMut(VipUpstream) -> Result<ModuleResponse, ModuleResponse>,
{
    let primary_kind = match ctx.identity {
        Platform::Lite => VipUpstream::UnionVip,
        Platform::Standard => VipUpstream::StandardVipV3,
    };
    let mut primary = fetch(primary_kind)?;

    // 标准版：官方 V3 主查询若网络/业务失败或未给出 data 对象，先回退官方 V2 `vipinfoV2` 作为主响应，
    // 避免把概念版联合会员或空错误对象当成标准版会员结果。V2 也不可用时保留 V3 原始响应。
    if ctx.identity == Platform::Standard && !primary_usable(&primary) {
        if let Ok(v2) = fetch(VipUpstream::StandardVipV2) {
            if primary_usable(&v2) {
                primary = v2;
            }
        }
    }

    let mut body = primary.body.to_json();
    if !body.get("data").map(Value::is_object).unwrap_or(false) {
        return Ok(primary);
    }

    let mut fallbacks: Vec<(&'static str, Value)> = Vec::new();
    if ctx.identity == Platform::Standard && vip_upstream_ok(&body) {
        let need_fallback = {
            let d = body.get("data").unwrap();
            positive_field_in(d, "svip_level").is_none() || positive_field_in(d, "svip_score").is_none()
        };
        if need_fallback {
            if let Some(d) = vip_fallback_data(fetch(VipUpstream::UserDetail)) {
                fallbacks.push(("user_detail", d));
            }
            let still_missing_level = {
                let merged: Vec<&Value> = fallbacks.iter().map(|(_, d)| d).collect();
                positive_field_in(body.get("data").unwrap(), "svip_level").is_none()
                    && !merged.iter().any(|d| positive_field_in(d, "svip_level").is_some())
            };
            if still_missing_level {
                if let Some(d) = vip_fallback_data(fetch(VipUpstream::UserInfo)) {
                    fallbacks.push(("user_info", d));
                }
            }
        }
    }

    let summary = build_membership_summary(ctx.identity, body.get("data").unwrap(), &fallbacks);
    // 标准版专用：基于官方 Player QualityFeeUtils.B/D 的音质权益矩阵提示（与 6 字段
    // membership_summary 平级，绝不修改其固定字段契约；概念版账号体系不同不注入）。
    let quality_rights = if ctx.identity == Platform::Standard {
        let f = effective_vip_fields(body.get("data").unwrap(), &fallbacks);
        let vip_assets = vip_assets_expand_in(body.get("data").unwrap(), &fallbacks);
        Some(crate::modules::quality::vip_quality_rights(
            f.user_type,
            f.vip_type,
            f.m_type,
            vip_assets.as_ref(),
        ))
    } else {
        None
    };
    if let Some(Value::Object(map)) = body.get_mut("data") {
        map.insert("membership_summary".to_string(), summary);
        if let Some(qr) = quality_rights {
            map.insert("quality_rights".to_string(), qr);
        }
    }
    primary.body.set_json(body);
    Ok(primary)
}

/// user_grade_info.js → /user/grade/info（听歌等级信息查询与听歌时长上报，v2/lite 协议）。
///
/// 本工程为概念版（lite）平台（appid=3116, clientver=11440, lite key），
/// 只走 v2 协议（userinfo.user.kugou.com/v2/get_grade_info），上报按 diff_sec 累加记账。
/// - 查询模式（默认）：返回服务器当前累计听歌时长/等级/积分
/// - 上报模式（同时传 d_sec + diff_sec）：同步本地累计时长
///
/// 对齐 JS buildV2：dataMap 经 JSON.stringify 作为 text/plain body，p 为
/// RSA raw 加密（查询 {clienttime,userid} / 上报 {token,md5}），key 为
/// MD5(appid + liteKey + clientver + clienttime)。
pub fn handle_grade_info(q: &Value, ctx: &Ctx) -> Result<ModuleResponse, ModuleResponse> {
    let token = param_or_cookie_str(q, "token", "");
    // JS `Number(params?.userid || params?.cookie?.userid || 0)`：body 中为数字
    let userid = param_or_cookie_str(q, "userid", "0")
        .trim()
        .parse::<i64>()
        .unwrap_or(0);
    let mid = c_str(q, "KUGOU_API_MID");
    let dfid = param_or_cookie_str(q, "dfid", "-");
    let uuid = param_or_cookie_str(q, "uuid", "-");
    let type_ = q_num(q, "type", 1);
    let clienttime = now_secs();

    // 上报模式：d_sec 与 diff_sec 同时存在（JS `params?.d_sec != null && params?.diff_sec != null`）
    let is_report = q.get("d_sec").is_some() && q.get("diff_sec").is_some();

    // p：查询 RSA({clienttime,userid})；上报 RSA({token,md5})
    let p = if is_report {
        let d_sec = q_num(q, "d_sec", 0);
        let diff_sec = q_num(q, "diff_sec", 0);
        let y_type = q_num(q, "y_type", 0);
        let m_type = q_num(q, "m_type", 0);
        // md5 = MD5(d_sec + diff_sec + y_type + m_type)
        let md5 = crypto_md5_str(&format!("{}{}{}{}", d_sec, diff_sec, y_type, m_type));
        crypto_rsa_encrypt(
            &json_stringify(&json!({ "token": token, "md5": md5 })),
            Some(ctx.identity.rsa_public_key()),
        )
            .to_uppercase()
    } else {
        crypto_rsa_encrypt(
            &json_stringify(&json!({ "clienttime": clienttime, "userid": userid })),
            Some(ctx.identity.rsa_public_key()),
        )
        .to_uppercase()
    };

    // 请求校验 key：MD5(appid + appkey + clientver + clienttime)
    let key = sign_params_key_for(ctx.identity, &clienttime.to_string(), "", "");

    // dataMap：按 JS 插入顺序（serde_json preserve_order），appid/clientver 为字符串，
    // clienttime/userid/type 与上报数值为数字。
    let mut dm: Map<String, Value> = Map::new();
    dm.insert("mid".to_string(), json!(mid));
    dm.insert("type".to_string(), json!(type_));
    dm.insert("uuid".to_string(), json!(uuid));
    dm.insert("userid".to_string(), json!(userid));
    if is_report {
        dm.insert("d_sec".to_string(), json!(q_num(q, "d_sec", 0)));
        dm.insert("diff_sec".to_string(), json!(q_num(q, "diff_sec", 0)));
        dm.insert("y_type".to_string(), json!(q_num(q, "y_type", 0)));
        dm.insert("m_type".to_string(), json!(q_num(q, "m_type", 0)));
    }
    dm.insert("p".to_string(), json!(p));
    dm.insert("appid".to_string(), json!(ctx.identity.appid()));
    dm.insert("clientver".to_string(), json!(ctx.identity.clientver()));
    dm.insert("clienttime".to_string(), json!(clienttime));
    dm.insert("key".to_string(), json!(key));

    // 模拟客户端随机 KG-THash（固定 7 位 hex，与 handle_cloud_upload 一致）
    let thash = format!("{:07x}", (now_epoch_secs() as u64) & 0x0FFF_FFFF);

    // 先序列化 body（dm 随后被 move 进 body，日志复用该字符串）
    let body_str = json_stringify(&Value::Object(dm));

    let opts = RequestOptions::new("/v2/get_grade_info")
        .base_url("http://userinfo.user.kugou.com")
        .post("/v2/get_grade_info")
        .params(json!({ "dfid": dfid }))
        .string_body(body_str.clone())
        .cookie(q_cookie(q))
        .header("Content-Type", "text/plain; charset=ISO-8859-1")
        .header(
            "User-Agent",
            &format!(
                "Android15-1070-{}-201-0-get_user_grade_info-wifi",
                ctx.identity.clientver()
            ),
        )
        .header("KG-THash", &thash)
        .header("KG-Rec", "1")
        .header("KG-RC", "1")
        .clear_default_params(true)
        .not_signature(true)
        // 上游 get_grade_info 偶发无响应/极慢：单独收紧为 8s，先于客户端 dio 15s 超时
        // 放弃，避免「客户端已超时、本地服务器继续空转到 20s」的空耗，以及连续失败
        // 每次再触发最长 20s 查询重同步的叠加卡顿。
        .timeout_secs(8);

    // 调试日志：确认上报/查询请求与上游返回（听歌时长不生效排查用）
    eprintln!(
        "[GRADE-DEBUG] is_report={} userid={} mid={} dfid={} body={}",
        is_report, userid, mid, dfid, body_str,
    );
    let res = ctx.send(&opts)?;
    eprintln!(
        "[GRADE-DEBUG] status={} body={}",
        res.status,
        json_stringify(&res.body.to_json()),
    );
    Ok(res)
}

/// user_purchased_songs.js → /user/purchased/songs（已购单曲列表）。
pub fn handle_purchased_songs(q: &Value, ctx: &Ctx) -> Result<ModuleResponse, ModuleResponse> {
    let userid = cookie_or_param_num(q, "userid", 0);
    let token = cookie_or_param_str(q, "token", "");
    // 上游 Go 结构体 GetGoodsParam.appid 是 int，而 config::APP_ID 是字符串；
    // 直接发 "3116" 上游即 502 `json: cannot unmarshal string into Go struct field
    // GetGoodsParam.appid of type int`（真机实测）。身份必须留在概念版：
    // 换成标准版 1005 上游回 error_code=20018（登录已过期），概念版 token 不认标准版 appid。
    let dm = json!({
        "appid": ctx.identity.appid_num(),
        "userid": userid,
        "token": token,
        "page": q_num(q, "page", 1),
        "pagesize": q_num(q, "pagesize", 50),
        "clientver": ctx.identity.clientver(),
        "deleted": 0,
        "need_audio_info": 1,
        "area_code": "1",
    });
    forward(
        q, ctx, "POST", "/openapi/copyright/v1/audio/get_goods", None,
        None, Some(dm), "android", &[], false, false,
    )
}

/// user_purchased_albums.js → /user/purchased/albums（已购专辑列表）。
pub fn handle_purchased_albums(q: &Value, ctx: &Ctx) -> Result<ModuleResponse, ModuleResponse> {
    let userid = cookie_or_param_num(q, "userid", 0);
    let token = cookie_or_param_str(q, "token", "");
    // 同 handle_purchased_songs：appid 必须是数字，身份保持概念版。
    let dm = json!({
        "appid": ctx.identity.appid_num(),
        "userid": userid,
        "token": token,
        "page": q_num(q, "page", 1),
        "pagesize": q_num(q, "pagesize", 15),
        "clientver": ctx.identity.clientver(),
        "deleted": 0,
    });
    forward(
        q, ctx, "POST", "/openapi/v1/copyright/get_album_goods", None,
        None, Some(dm), "android", &[], false, false,
    )
}

#[cfg(test)]
mod cloud_upload_tests {
    use super::{normalize_match_candidate, ChannelReader};
    use serde_json::json;
    use std::io::Read;
    use std::sync::mpsc;

    #[test]
    fn channel_reader_joins_chunks_until_sender_drop() {
        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        tx.send(b"line1\n".to_vec()).unwrap();
        let mut line = br#"{"type":"result"}"#.to_vec();
        line.extend_from_slice(b"\n");
        tx.send(line).unwrap();
        drop(tx);

        let mut reader = ChannelReader::new(rx);
        let mut all = Vec::new();
        reader.read_to_end(&mut all).unwrap();
        assert_eq!(all, b"line1\n{\"type\":\"result\"}\n");
    }

    #[test]
    fn channel_reader_reads_partial_then_rest_then_eof() {
        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        tx.send(b"abcdef\n".to_vec()).unwrap();
        drop(tx);

        let mut reader = ChannelReader::new(rx);
        let mut head = [0u8; 3];
        assert_eq!(reader.read(&mut head).unwrap(), 3);
        assert_eq!(&head, b"abc");

        let mut rest = Vec::new();
        reader.read_to_end(&mut rest).unwrap();
        assert_eq!(rest, b"def\n");

        let mut eof = Vec::new();
        assert_eq!(reader.read_to_end(&mut eof).unwrap(), 0);
    }

    #[test]
    fn normalize_match_candidate_takes_first_of_array_and_picks_names() {
        let item = json!([{
            "album_audio_id": "12345",
            "hash": "aaa",
            "audio_info": {
                "audio_id": 678,
                "hash": "std_hash",
                "ori_audio_name": "官方歌名",
                "author_name": "官方歌手",
                "album_info": {"name": "官方专辑"},
            },
        }]);
        let m = normalize_match_candidate(&item).expect("should match");
        assert_eq!(m.get("album_audio_id").and_then(|v| v.as_i64()), Some(12345));
        assert_eq!(m.get("audio_id").and_then(|v| v.as_i64()), Some(678));
        assert_eq!(m.get("hash").and_then(|v| v.as_str()), Some("std_hash"));
        assert_eq!(m.get("audio_name").and_then(|v| v.as_str()), Some("官方歌名"));
        assert_eq!(m.get("author_name").and_then(|v| v.as_str()), Some("官方歌手"));
    }

    #[test]
    fn normalize_match_candidate_falls_back_to_audio_name_then_misses() {
        let fallback = json!({
            "audio_id": 0,
            "album_audio_id": 0,
            "hash": "x",
            "audio_info": {"audio_name": "次选名", "songname": "再次选"},
        });
        let m = normalize_match_candidate(&fallback).expect("hash present so matched");
        assert_eq!(m.get("audio_name").and_then(|v| v.as_str()), Some("次选名"));

        let miss = json!({"album_audio_id": 0, "audio_id": 0, "hash": ""});
        assert!(normalize_match_candidate(&miss).is_none());
    }
}

#[cfg(test)]
mod follow_paging_tests {
    use super::apply_follow_pagination;
    use serde_json::json;

    #[test]
    fn follow_paging_preserves_legacy_request_without_parameters() {
        let mut data = json!({"merge": 2});
        apply_follow_pagination(&json!({}), &mut data);
        assert_eq!(data, json!({"merge": 2}));
    }

    #[test]
    fn follow_paging_forwards_numeric_query_parameters() {
        let mut data = json!({"merge": 2});
        apply_follow_pagination(&json!({"page": "2", "pagesize": "100"}), &mut data);
        assert_eq!(data, json!({"merge": 2, "page": 2, "pagesize": 100}));
    }
}

// ---------------------------------------------------------------------------
// 概念版会员产品批量查询（YVipInfo）：/user/batch/union/vipinfo 与网关 v1 版
// 上游：module/user_batch_union_vipinfo.js（v2 直连 kugouvip.kugou.com）、
//       module/user_batch_union_vipinfo_v1.js（v1 走网关，含 svip_level/svip_score）
// ---------------------------------------------------------------------------

/// 批量查询概念版会员产品 v2 → /user/batch/union/vipinfo。
///
/// body：`{get_type, busi_type, useridlist, clientappid, kugouid?, clienttoken?}`，
/// 直连 kugouvip.kugou.com，Android 签名（lite 身份）。无可用 userid 时
/// 上游直接回空 `busi_vip`，不发请求。
pub fn handle_batch_union_vipinfo(q: &Value, ctx: &Ctx) -> Result<ModuleResponse, ModuleResponse> {
    let ids = crate::concept::user_ids(q, &["useridlist", "userids", "userid_list"], 20);
    if ids.is_empty() {
        return Ok(ModuleResponse {
            status: 200,
            body: BodyValue::Json(json!({
                "status": 1,
                "error_code": 0,
                "data": { "busi_vip": {} },
            })),
            cookie: Vec::new(),
            headers: HashMap::new(),
        });
    }
    let kugouid = crate::concept::to_int(q, "kugouid")
        .or_else(|| crate::concept::to_int(q, "userid"))
        .or_else(|| {
            let c = c_str(q, "userid");
            c.trim().parse::<i64>().ok()
        })
        .unwrap_or(0);
    let token = {
        let t = q_str(q, "clienttoken", "");
        if !t.is_empty() {
            t
        } else {
            let t2 = q_str(q, "token", "");
            if t2.is_empty() {
                c_str(q, "token")
            } else {
                t2
            }
        }
    };
    let mut dm = Map::new();
    dm.insert("get_type".into(), json!(q_str(q, "get_type", "2")));
    dm.insert("busi_type".into(), json!(q_str(q, "busi_type", "concept")));
    dm.insert("useridlist".into(), json!(ids));
    let clientappid = {
        let v = q_str(q, "clientappid", "");
        if v.is_empty() {
            c_str(q, "appid")
        } else {
            v
        }
    };
    dm.insert("clientappid".into(), json!(clientappid));
    if kugouid > 0 {
        dm.insert("kugouid".into(), json!(kugouid.to_string()));
    }
    if !token.is_empty() {
        dm.insert("clienttoken".into(), json!(token));
    }
    forward(
        q, ctx, "POST", "/v2/batch_union_vipinfo", Some("https://kugouvip.kugou.com"),
        None, Some(Value::Object(dm)), "android",
        &[("Content-Type", "application/json; charset=utf-8")], false, false,
    )
}

/// 概念版会员结构查询 v1 → /user/batch/union/vipinfo/v1。
///
/// 走网关（路径前缀 `kugouvip`），URL 侧用 `kugouid` + `clienttoken` 而非
/// `userid` + `token`；响应是数组形态（main_vip_list / busi_vip_list），
/// 条目多出 `svip_level` / `svip_score`。
pub fn handle_batch_union_vipinfo_v1(q: &Value, ctx: &Ctx) -> Result<ModuleResponse, ModuleResponse> {
    let userid = param_or_cookie_str(q, "userid", "");
    let token = {
        let t = q_str(q, "clienttoken", "");
        if !t.is_empty() {
            t
        } else {
            let t2 = q_str(q, "token", "");
            if t2.is_empty() {
                c_str(q, "token")
            } else {
                t2
            }
        }
    };
    let kugouid = {
        let v = q_str(q, "kugouid", "");
        if v.is_empty() { userid.clone() } else { v }
    };
    let ids = if q.get("useridlist").is_some() {
        crate::concept::user_ids(q, &["useridlist"], 20)
    } else {
        crate::concept::user_ids(q, &["useridlist"], 20)
            .into_iter()
            .chain(userid.trim().parse::<i64>().ok().filter(|v| *v > 0))
            .collect()
    };
    if ids.is_empty() {
        return Err(crate::concept::fail(
            "useridlist 为空：请传入用户 ID 或携带含 userid 的 cookie",
        ));
    }
    let data = json!({
        "product_type": q_str(q, "product_type", "svip"),
        "busi_type": q_str(q, "busi_type", "concept"),
        "useridlist": ids,
        "get_type": crate::concept::int_or(q, "get_type", 3),
    });
    let clienttime = crate::concept::client_time_secs();
    let c = crate::concept::cred(q);
    let mut query = Map::new();
    query.insert("appid".into(), json!(crate::concept::APPID));
    query.insert("clientver".into(), json!(crate::concept::CLIENTVER));
    query.insert("mid".into(), json!(c.mid));
    query.insert("uuid".into(), json!("-"));
    query.insert("dfid".into(), json!(c.dfid));
    query.insert("kugouid".into(), json!(kugouid));
    query.insert("clienttoken".into(), json!(token));
    query.insert("clientappid".into(), json!(crate::concept::APPID));
    query.insert("srcappid".into(), json!(crate::concept::SRC_APPID));
    query.insert("clienttime".into(), json!(clienttime));
    crate::concept::request(
        q, ctx, "POST", None, "/kugouvip/v1/batch_union_vipinfo", query,
        Some(data.to_string()), "mobileCallProtocol-wifi",
        &[
            ("Content-Type", "application/json"),
            ("KG-FAKE", &kugouid),
        ],
    )
}

#[cfg(test)]
mod vip_detail_tests {
    use super::*;
    use serde_json::json;
    use std::cell::RefCell;
    use std::rc::Rc;

    const STANDARD_FIXTURE: &str =
        include_str!("../../tests/fixtures/user_vip_detail_standard_suvip3_sample.json");
    const LITE_FIXTURE: &str =
        include_str!("../../tests/fixtures/user_vip_detail_lite_concept_sample.json");
    const V3_STANDARD_FIXTURE: &str =
        include_str!("../../tests/fixtures/vip_info_detail_v3_standard_sample.json");

    fn ok_module(v: Value) -> Result<ModuleResponse, ModuleResponse> {
        Ok(ModuleResponse {
            status: 200,
            body: BodyValue::Json(v),
            cookie: Vec::new(),
            headers: HashMap::new(),
        })
    }

    fn ctx_for(identity: Platform) -> Ctx {
        Ctx {
            ip: String::new(),
            body_bytes: None,
            identity,
        }
    }

    fn sample_q() -> Value {
        // 测试凭证为虚构占位串，断言响应绝不回显该值
        json!({
            "cookie": {
                "token": "SECRET_TOKEN_VALUE",
                "vip_token": "SECRET_VIP_TOKEN_VALUE",
                "userid": "10000001",
            }
        })
    }

    fn data_without_summary(mut body: Value) -> Value {
        if let Some(map) = body.get_mut("data").and_then(Value::as_object_mut) {
            map.remove("membership_summary");
            map.remove("quality_rights");
        }
        body.get("data").cloned().unwrap_or(Value::Null)
    }

    #[test]
    fn standard_suvip3_primary_summary_and_raw_fields_preserved() {
        let fixture: Value = serde_json::from_str(STANDARD_FIXTURE).unwrap();
        let fixture_in = fixture.clone();
        let calls = Rc::new(RefCell::new(Vec::new()));
        let calls_in = Rc::clone(&calls);
        let ctx = ctx_for(Platform::Standard);
        let res = vip_detail_core(&ctx, move |kind| {
            calls_in.borrow_mut().push(kind);
            assert_eq!(kind, VipUpstream::StandardVipV3, "svip_level/score 已有效时不应触发后备");
            ok_module(fixture_in.clone())
        })
        .unwrap();

        let body = res.body.to_json();
        let s = &body["data"]["membership_summary"];
        assert_eq!(s["identity"], "standard");
        assert_eq!(s["is_member"], true);
        assert_eq!(s["member_type"], "suvip");
        assert_eq!(s["level"], 3);
        assert_eq!(s["growth_score"], 2345);
        assert_eq!(s["level_source"], "svip_level");
        assert_eq!(s.as_object().unwrap().len(), 6, "summary 契约字段固定为 6 个");
        assert_eq!(calls.borrow().as_slice(), &[VipUpstream::StandardVipV3]);

        // 原始字段逐字节保留，vip_type 不被当作 level，也不伪造 vip_level
        let raw_expected = fixture["data"].clone();
        assert_eq!(data_without_summary(body.clone()), raw_expected);
        assert_eq!(body["data"]["vip_type"], 6);
        assert!(body["data"].get("vip_level").is_none());
        assert!(body["data"]["su_vip_begin_time"].is_string());
        assert!(body["data"]["busi_vip"].is_array());
        let text = crate::util::json_stringify(&body);
        assert!(!text.contains("SECRET_TOKEN_VALUE"));
        assert!(!text.contains("SECRET_VIP_TOKEN_VALUE"));
        assert!(!crate::util::json_stringify(s).contains("VIP "));
    }

    #[test]
    fn standard_vip_type_6_alone_without_user_type_bit_is_suvip() {
        let primary = json!({
            "vip_type": 6, "user_type": 0, "svip_level": 3, "svip_score": 99, "busi_vip": []
        });
        let s = build_membership_summary(Platform::Standard, &primary, &[]);
        assert_eq!(s["member_type"], "suvip");
        assert_eq!(s["is_member"], true);
        assert_eq!(s["level"], 3);
        assert_eq!(s["growth_score"], 99);
    }

    #[test]
    fn non_member_or_zero_level_never_outputs_fake_level() {
        // 非会员：主查询与所有后备均为 0，level/growth_score 均为 null
        let empty_primary = json!({
            "vip_type": 0, "user_type": 0, "is_vip": 0, "svip_level": 0, "svip_score": 0,
            "busi_vip": [{"product_type": "svip", "busi_type": "concept", "is_vip": 1}]
        });
        let ctx = ctx_for(Platform::Standard);
        let res = vip_detail_core(&ctx, |kind| match kind {
            VipUpstream::StandardVipV3 => ok_module(json!({ "status": 1, "data": empty_primary })),
            VipUpstream::StandardVipV2 => panic!("V3 已返回可用 data 对象，不应回退 V2"),
            VipUpstream::UserDetail => ok_module(json!({
                "status": 1, "data": { "vip_type": 0, "user_type": 0, "svip_level": 0, "svip_score": 0 }
            })),
            VipUpstream::UserInfo => ok_module(json!({
                "status": 1, "data": { "svip_level": 0, "svip_score": 0 }
            })),
            VipUpstream::UnionVip => panic!("standard 主链路不得请求概念版 get_union_vip"),
        })
        .unwrap();
        let body = res.body.to_json();
        let s = &body["data"]["membership_summary"];
        assert_eq!(s["identity"], "standard");
        assert_eq!(s["is_member"], false, "standard 不能用 busi_vip 概念会员判定主站会员");
        assert_eq!(s["member_type"], "none");
        assert!(s["level"].is_null(), "level=0 必须输出 null，不得出现 SVIP 0");
        assert!(s["level_source"].is_null());
        assert!(s["growth_score"].is_null());
        assert!(!s.to_string().contains("SVIP") && !s.to_string().contains("VIP "));

        // 即使已判定为 suvip（user_type&16），svip_level=0 时 level 仍为 null
        let svip_no_level = json!({ "vip_type": 6, "user_type": 16, "svip_level": 0, "svip_score": 0 });
        let s2 = build_membership_summary(Platform::Standard, &svip_no_level, &[]);
        assert_eq!(s2["member_type"], "suvip");
        assert_eq!(s2["is_member"], true);
        assert!(s2["level"].is_null());
        assert!(s2["level_source"].is_null());
        assert!(s2["growth_score"].is_null());
    }

    #[test]
    fn lite_keeps_legacy_request_and_concept_summary() {
        let fixture: Value = serde_json::from_str(LITE_FIXTURE).unwrap();
        let fixture_in = fixture.clone();
        let kinds = Rc::new(RefCell::new(Vec::new()));
        let kinds_in = Rc::clone(&kinds);
        let ctx = ctx_for(Platform::Lite);
        let res = vip_detail_core(&ctx, move |kind| {
            kinds_in.borrow_mut().push(kind);
            ok_module(fixture_in.clone())
        })
        .unwrap();
        assert_eq!(kinds.borrow().as_slice(), &[VipUpstream::UnionVip], "lite 不走后备");
        // lite busi_type 即使外部传了别的值也固定 concept
        let params = union_vip_params(&json!({ "busi_type": "other" }), Platform::Lite);
        assert_eq!(params["busi_type"], "concept");
        let std_params = union_vip_params(&json!({ "busi_type": "main" }), Platform::Standard);
        assert_eq!(std_params["busi_type"], "main");

        let body = res.body.to_json();
        let s = &body["data"]["membership_summary"];
        assert_eq!(s["identity"], "lite");
        assert_eq!(s["is_member"], true, "概念版签到 svip 属于会员");
        assert_eq!(s["member_type"], "vip", "概念版 VIP 不等于 suvip");
        assert!(s["level"].is_null(), "svip_level=0 时 level 为 null");
        assert_eq!(data_without_summary(body), fixture["data"].clone());

        // 概念版成长等级非 0 时按 lite 口径输出 level，且 member_type 仍是 vip 而非 suvip
        let lite_growth = json!({
            "vip_type": 0, "user_type": 0, "svip_level": 5, "svip_score": 800,
            "busi_vip": [{"product_type": "svip", "busi_type": "concept", "is_vip": 1}]
        });
        let s2 = build_membership_summary(Platform::Lite, &lite_growth, &[]);
        assert_eq!(s2["member_type"], "vip");
        assert_eq!(s2["level"], 5);
        assert_eq!(s2["growth_score"], 800);
        assert_eq!(s2["level_source"], "svip_level");
    }

    #[test]
    fn standard_fallback_fills_summary_without_rewriting_raw() {
        let ctx = ctx_for(Platform::Standard);
        let calls = Rc::new(RefCell::new(Vec::new()));
        let calls_in = Rc::clone(&calls);
        let res = vip_detail_core(&ctx, move |kind| {
            calls_in.borrow_mut().push(kind);
            match kind {
                VipUpstream::StandardVipV3 => ok_module(json!({
                    "status": 1,
                    "data": {
                        "vip_type": 0, "user_type": 0, "svip_level": 0, "svip_score": 0,
                        "su_vip_begin_time": "", "su_vip_end_time": "",
                        "busi_vip": [{"product_type": "svip", "busi_type": "concept", "is_vip": 1}]
                    }
                })),
                VipUpstream::StandardVipV2 => panic!("V3 已返回可用 data 对象，不应回退 V2"),
                VipUpstream::UserDetail => ok_module(json!({
                    "status": 1,
                    "data": { "vip_type": 6, "user_type": 16, "svip_level": 3, "svip_score": 4321 }
                })),
                VipUpstream::UserInfo => panic!("UserDetail 已补齐 svip_level，不应再请求 UserInfo"),
                VipUpstream::UnionVip => panic!("standard 主链路不得请求概念版 get_union_vip"),
            }
        })
        .unwrap();

        assert_eq!(
            calls.borrow().as_slice(),
            &[VipUpstream::StandardVipV3, VipUpstream::UserDetail]
        );
        let body = res.body.to_json();
        let s = &body["data"]["membership_summary"];
        assert_eq!(s["member_type"], "suvip");
        assert_eq!(s["level"], 3);
        assert_eq!(s["growth_score"], 4321);
        assert_eq!(s["level_source"], "user_detail.svip_level");
        // 原始字段不被后备数据改写
        assert_eq!(body["data"]["vip_type"], 0);
        assert_eq!(body["data"]["svip_level"], 0);
        assert_eq!(body["data"]["svip_score"], 0);
        assert!(body["data"].get("vip_level").is_none());
    }

    #[test]
    fn standard_fallback_chain_reaches_user_info_and_survives_fallback_failure() {
        let ctx = ctx_for(Platform::Standard);
        let res = vip_detail_core(&ctx, |kind| match kind {
            VipUpstream::StandardVipV3 => ok_module(json!({
                "status": 1, "data": { "vip_type": 6, "user_type": 16, "svip_level": 0 }
            })),
            VipUpstream::StandardVipV2 => panic!("V3 已返回可用 data 对象，不应回退 V2"),
            VipUpstream::UserDetail => ok_module(json!({
                "status": 0, "error_code": 20017, "data": {}
            })),
            VipUpstream::UserInfo => ok_module(json!({
                "status": 1, "data": { "svip_level": "3", "svip_score": "120" }
            })),
            VipUpstream::UnionVip => panic!("standard 主链路不得请求概念版 get_union_vip"),
        })
        .unwrap();
        let body = res.body.to_json();
        let s = &body["data"]["membership_summary"];
        assert_eq!(s["level"], 3, "兼容字符串数字");
        assert_eq!(s["level_source"], "user_info.svip_level");
        assert_eq!(s["growth_score"], 120);

        // 后备全部失败时仍返回主查询结果与 summary，不报整体错误
        let failed = vip_detail_core(&ctx, |kind| match kind {
            VipUpstream::StandardVipV3 => ok_module(json!({
                "status": 1, "data": { "vip_type": 6, "user_type": 16, "svip_level": 0 }
            })),
            VipUpstream::UserDetail | VipUpstream::UserInfo => {
                Err(ModuleResponse {
                    status: 502,
                    body: BodyValue::Json(json!({"status": 0})),
                    cookie: Vec::new(),
                    headers: HashMap::new(),
                })
            }
            VipUpstream::StandardVipV2 | VipUpstream::UnionVip => {
                panic!("V3 已可用或身份为 standard，不应请求该分支")
            }
        });
        assert!(failed.is_ok());
        let body = failed.unwrap().body.to_json();
        assert_eq!(body["data"]["membership_summary"]["member_type"], "suvip");
        assert!(body["data"]["membership_summary"]["level"].is_null());
    }

    #[test]
    fn identity_switch_isolation_for_same_userid() {
        let q = sample_q();
        assert_eq!(q["cookie"]["userid"], "10000001");

        let run = |identity: Platform| {
            let ctx = ctx_for(identity);
            let expected_identity = identity;
            let res = vip_detail_core(&ctx, move |kind| {
                assert_eq!(
                    kind,
                    match expected_identity {
                        Platform::Standard => VipUpstream::StandardVipV3,
                        Platform::Lite => VipUpstream::UnionVip,
                    }
                );
                match expected_identity {
                    Platform::Standard => ok_module(json!({
                        "status": 1,
                        "data": { "vip_type": 6, "user_type": 16, "svip_level": 3, "svip_score": 3000 }
                    })),
                    Platform::Lite => ok_module(json!({
                        "status": 1,
                        "data": {
                            "vip_type": 0, "user_type": 0, "svip_level": 7, "svip_score": 70,
                            "busi_vip": [{"product_type": "svip", "busi_type": "concept", "is_vip": 1}]
                        }
                    })),
                }
            })
            .unwrap();
            res.body.to_json()["data"]["membership_summary"].clone()
        };

        let std1 = run(Platform::Standard);
        let lite = run(Platform::Lite);
        let std2 = run(Platform::Standard);

        assert_eq!(std1["identity"], "standard");
        assert_eq!(std1["member_type"], "suvip");
        assert_eq!(std1["level"], 3);
        assert_eq!(std1["growth_score"], 3000);

        assert_eq!(lite["identity"], "lite");
        assert_eq!(lite["member_type"], "vip");
        assert_eq!(lite["level"], 7);
        assert_eq!(lite["growth_score"], 70);

        assert_eq!(std1, std2, "切回 standard 后结果不串 lite 缓存/状态");
        assert_ne!(std1["level"], lite["level"]);
    }

    #[test]
    fn union_vip_request_uses_identity_appid_clientver_over_http() {
        let q = sample_q();
        for identity in [Platform::Lite, Platform::Standard] {
            let server = tiny_http::Server::http(("127.0.0.1", 0)).unwrap();
            let address = server.server_addr().to_ip().unwrap();
            let handle = std::thread::spawn(move || {
                let req = server.recv().expect("local fixture receives request");
                let url = req.url().to_string();
                req.respond(tiny_http::Response::from_data(
                    br#"{"status":1,"data":{"vip_type":0,"svip_level":0}}"#.to_vec(),
                ))
                .expect("respond");
                url
            });
            let ctx = ctx_for(identity);
            let mut opts = union_vip_options(&q, &ctx);
            opts.base_url = Some(format!("http://{address}"));
            let res = ctx.send(&opts).expect("local fixture success");
            assert_eq!(res.status, 200);
            let url = handle.join().unwrap();
            let query = url.split_once('?').map(|(_, s)| s).unwrap_or("");
            let pairs: std::collections::HashMap<String, String> = query
                .split('&')
                .filter_map(|kv| kv.split_once('='))
                .map(|(k, v)| {
                    (k.to_string(), crate::util::percent_decode_preserve_plus(v))
                })
                .collect();
            assert_eq!(pairs.get("appid").map(String::as_str), Some(identity.appid()));
            assert_eq!(
                pairs.get("clientver").map(String::as_str),
                Some(identity.clientver())
            );
            assert_eq!(pairs.get("busi_type").map(String::as_str), Some("concept"));
            assert!(pairs.contains_key("signature"));
        }
    }

    fn query_pairs(url: &str) -> std::collections::HashMap<String, String> {
        let query = url.split_once('?').map(|(_, s)| s).unwrap_or("");
        query
            .split('&')
            .filter(|s| !s.is_empty())
            .filter_map(|kv| kv.split_once('='))
            .map(|(k, v)| {
                (
                    crate::util::percent_decode_preserve_plus(k),
                    crate::util::percent_decode_preserve_plus(v),
                )
            })
            .collect()
    }

    #[test]
    fn standard_v3_fixture_matches_official_svip3_semantics() {
        let fixture: Value = serde_json::from_str(V3_STANDARD_FIXTURE).unwrap();
        let fixture_in = fixture.clone();
        let calls = Rc::new(RefCell::new(Vec::new()));
        let calls_in = Rc::clone(&calls);
        let ctx = ctx_for(Platform::Standard);
        let res = vip_detail_core(&ctx, move |kind| {
            calls_in.borrow_mut().push(kind);
            ok_module(fixture_in.clone())
        })
        .unwrap();
        assert_eq!(calls.borrow().as_slice(), &[VipUpstream::StandardVipV3]);
        let body = res.body.to_json();
        let s = &body["data"]["membership_summary"];
        assert_eq!(s["identity"], "standard");
        assert_eq!(s["is_member"], true);
        assert_eq!(s["member_type"], "suvip");
        assert_eq!(s["level"], 3);
        assert_eq!(s["growth_score"], 3456);
        assert_eq!(s["level_source"], "svip_level");
        assert_eq!(data_without_summary(body.clone()), fixture["data"].clone());
        assert_eq!(body["data"]["user_type"], 24);
        assert_eq!(body["data"]["vip_type"], 6);
        assert!(body["data"].get("vip_level").is_none());
        assert!(body["data"].get("busi_vip").is_none());
    }

    #[test]
    fn standard_v3_failure_falls_back_to_v2_as_primary_and_keeps_v3_when_v2_fails() {
        let ctx = ctx_for(Platform::Standard);
        let calls = Rc::new(RefCell::new(Vec::new()));
        let calls_in = Rc::clone(&calls);
        // Case A：V3 业务失败（status=0）→ V2 成功，主响应整体切换为 V2
        let res = vip_detail_core(&ctx, move |kind| {
            calls_in.borrow_mut().push(kind);
            match kind {
                VipUpstream::StandardVipV3 => ok_module(json!({
                    "status": 0, "error_code": 20010, "data": {}
                })),
                VipUpstream::StandardVipV2 => ok_module(json!({
                    "status": 1,
                    "data": {
                        "origin": "v2", "vip_type": 6, "user_type": 24,
                        "svip_level": 3, "svip_score": 3456
                    }
                })),
                _ => panic!("V2 已含有效 svip_level/svip_score，不应再请求其他后备"),
            }
        })
        .unwrap();
        assert_eq!(
            calls.borrow().as_slice(),
            &[VipUpstream::StandardVipV3, VipUpstream::StandardVipV2]
        );
        let body = res.body.to_json();
        assert_eq!(body["data"]["origin"], "v2");
        assert_eq!(body["data"]["membership_summary"]["member_type"], "suvip");
        assert_eq!(body["data"]["membership_summary"]["level"], 3);
        assert_eq!(body["data"]["membership_summary"]["level_source"], "svip_level");

        // Case B：V3 网络错误 + V2 也业务失败 → 保留 V3 原始响应（若有 data 对象则附 summary），不整体报错
        let ctx2 = ctx_for(Platform::Standard);
        let failed = vip_detail_core(&ctx2, |kind| match kind {
            VipUpstream::StandardVipV3 => Err(ModuleResponse {
                status: 502,
                body: BodyValue::Json(json!({"status": 0, "errmsg": "bad gateway"})),
                cookie: Vec::new(),
                headers: HashMap::new(),
            }),
            VipUpstream::StandardVipV2 => ok_module(json!({
                "status": 0, "error_code": 500, "data": {}
            })),
            _ => panic!("V3 Err 直接由 fetch(primary_kind)? 返回，不会触发后续请求"),
        });
        assert_eq!(failed.unwrap_err().status, 502);

        // Case C：V3 返回非成功但带 data 对象 + V2 也失败 → 用 V3 的 data 保留原始字段并给 summary
        let both_bad = vip_detail_core(&ctx_for(Platform::Standard), |kind| match kind {
            VipUpstream::StandardVipV3 => ok_module(json!({
                "status": 0, "errcode": 12345,
                "data": { "origin": "v3", "vip_type": 0, "svip_level": 0 }
            })),
            VipUpstream::StandardVipV2 => ok_module(json!({
                "status": 0, "errcode": 54321, "data": {}
            })),
            _ => panic!("V3 业务 status=0 时不进入 UserDetail/UserInfo 后备"),
        })
        .unwrap();
        let b = both_bad.body.to_json();
        assert_eq!(b["errcode"], 12345);
        assert_eq!(b["data"]["origin"], "v3");
        assert_eq!(b["data"]["membership_summary"]["identity"], "standard");
    }

    #[test]
    fn vip_type_5_excluded_and_regular_vip_and_user_type_bits() {
        // 官方 gn5/o.f 与 vh3/a 明确排除 vip_type=5
        let vt5 = json!({
            "vip_type": 5, "user_type": 0, "m_type": 0, "is_vip": 0,
            "svip_level": 3, "svip_score": 100
        });
        let s = build_membership_summary(Platform::Standard, &vt5, &[]);
        assert_eq!(s["member_type"], "none");
        assert_eq!(s["is_member"], false);
        assert!(s["level"].is_null(), "非会员即使有残留 svip_level 也不输出等级");

        for vt in 1..=4 {
            let d = json!({ "vip_type": vt, "user_type": 0, "svip_level": 0 });
            let s = build_membership_summary(Platform::Standard, &d, &[]);
            assert_eq!(s["member_type"], "vip", "vip_type={vt} 属普通 VIP");
            assert_eq!(s["is_member"], true);
            assert!(s["level"].is_null());
        }

        // user_type & 8 → sVIP（普通会员标记），user_type & 16 → superSVIP（优先于 &8）
        let ut8 = json!({ "vip_type": 0, "user_type": 8, "svip_level": 0 });
        assert_eq!(build_membership_summary(Platform::Standard, &ut8, &[])["member_type"], "vip");
        let ut24 = json!({ "vip_type": 6, "user_type": 24, "svip_level": 3, "svip_score": 50 });
        assert_eq!(build_membership_summary(Platform::Standard, &ut24, &[])["member_type"], "suvip");
    }

    #[test]
    fn vipinfo_nested_fields_are_read_and_reported_in_level_source() {
        let ctx = ctx_for(Platform::Standard);
        let calls = Rc::new(RefCell::new(Vec::new()));
        let calls_in = Rc::clone(&calls);
        // 顶层无有效字段、嵌套在 data.vipinfo（对应 gr3/m0.g0 / LoginHistoryUserManager 读取层级）
        let res = vip_detail_core(&ctx, move |kind| {
            calls_in.borrow_mut().push(kind);
            match kind {
                VipUpstream::StandardVipV3 => ok_module(json!({
                    "status": 1,
                    "data": {
                        "vip_type": 0, "svip_level": 0,
                        "vipinfo": { "vip_type": 6, "user_type": 16, "svip_level": 3, "svip_score": 777 }
                    }
                })),
                _ => panic!("vipinfo 中已含正值 svip_level/svip_score，不应触发后备"),
            }
        })
        .unwrap();
        assert_eq!(calls.borrow().as_slice(), &[VipUpstream::StandardVipV3]);
        let body = res.body.to_json();
        let s = &body["data"]["membership_summary"];
        assert_eq!(s["member_type"], "suvip");
        assert_eq!(s["level"], 3);
        assert_eq!(s["growth_score"], 777);
        assert_eq!(s["level_source"], "vipinfo.svip_level");
        assert_eq!(body["data"]["vip_type"], 0, "原始字段不被嵌套值改写");
        assert_eq!(body["data"]["svip_level"], 0);

        // 后备 UserInfo 返回嵌套 vipinfo 时 level_source 带 user_info.vipinfo. 前缀
        let s2_res = vip_detail_core(&ctx_for(Platform::Standard), |kind| match kind {
            VipUpstream::StandardVipV3 => ok_module(json!({
                "status": 1, "data": { "vip_type": 6, "user_type": 16, "svip_level": 0, "svip_score": 0 }
            })),
            VipUpstream::UserDetail => ok_module(json!({
                "status": 1, "data": { "vipinfo": { "svip_level": 0, "svip_score": 0 } }
            })),
            VipUpstream::UserInfo => ok_module(json!({
                "status": 1,
                "data": { "vipinfo": { "vip_type": 6, "user_type": 16, "svip_level": 4, "svip_score": 888 } }
            })),
            _ => panic!("V3 data 可用，不应回退 StandardVipV2/UnionVip"),
        })
        .unwrap();
        let s2_body = s2_res.body.to_json();
        let s2 = &s2_body["data"]["membership_summary"];
        assert_eq!(s2["level"], 4);
        assert_eq!(s2["growth_score"], 888);
        assert_eq!(s2["level_source"], "user_info.vipinfo.svip_level");
    }

    #[test]
    fn user_info_standard_v2_options_matches_official_protocol_shape() {
        let q = sample_q();
        let ctx = ctx_for(Platform::Standard);
        let opts = user_info_standard_v2_options(&q, &ctx);
        assert_eq!(opts.method, "POST");
        assert_eq!(opts.base_url.as_deref(), Some("https://relationuser.kugou.com"));
        assert_eq!(opts.url, "/v2/get_my_userinfo");
        assert_eq!(opts.identity, Some(Platform::Standard));

        let params = &opts.params;
        assert_eq!(params["plat"], 1);
        let ct = params["clienttime"].as_i64().expect("clienttime i64");
        let now = now_secs();
        assert!((now - 30..=now + 30).contains(&ct), "clienttime 必须是秒级时间戳");
        assert!(params.get("token").is_none(), "官方 V2 query 不放 token 字段本身（clienttoken 仅 VIP 查询用）");

        let body_json = match &opts.data {
            BodyData::Json(v) => v.clone(),
            other => panic!("期望 BodyData::Json，实际 {other:?}"),
        };
        let obj = body_json.as_object().unwrap();
        assert_eq!(obj.len(), 3, "官方 V2 body 根字段只有 userid/p/source");
        assert_eq!(body_json["userid"], 10000001);
        assert_eq!(body_json["source"], 0);
        assert!(body_json.get("key").is_none(), "V2 不带 v1 的 signParamsKey 字段");

        let p = body_json["p"].as_str().unwrap();
        assert!(p.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_lowercase()));
        // 确定性 raw RSA：同一秒级 clienttime + token 的 RSA 密文必须与 query clienttime 对应
        let expected_p = rsa_pk_upper(
            &json!({ "clienttime": ct, "token": "SECRET_TOKEN_VALUE" }),
            Platform::Standard,
        );
        assert_eq!(p, expected_p, "p 内 clienttime 必须与 query clienttime 使用同一秒值");
    }

    #[test]
    fn standard_vip_v3_and_v2_send_official_query_over_http() {
        let q = sample_q();
        for (is_v3, expected_path) in [
            (true, "/vipos/v1/vip_info/detail/query"),
            (false, "/vip/user/vipinfoV2"),
        ] {
            let server = tiny_http::Server::http(("127.0.0.1", 0)).unwrap();
            let address = server.server_addr().to_ip().unwrap();
            let handle = std::thread::spawn(move || {
                let req = server.recv().expect("local fixture receives request");
                let url = req.url().to_string();
                let kg_tid = req
                    .headers()
                    .iter()
                    .find(|h| h.field.equiv("KG-TID"))
                    .map(|h| h.value.as_str().to_string());
                req.respond(tiny_http::Response::from_data(
                    br#"{"status":1,"data":{"vip_type":6,"user_type":24,"svip_level":3,"svip_score":3456}}"#.to_vec(),
                ))
                .expect("respond");
                (url, kg_tid)
            });
            let ctx = ctx_for(Platform::Standard);
            let mut opts = if is_v3 {
                standard_vip_v3_options(&q, &ctx)
            } else {
                standard_vip_v2_options(&q, &ctx)
            };
            opts.base_url = Some(format!("http://{address}"));
            let res = ctx.send(&opts).expect("local fixture success");
            assert_eq!(res.status, 200);
            let (url, kg_tid) = handle.join().unwrap();
            assert_eq!(url.split('?').next().unwrap(), expected_path);
            assert_eq!(kg_tid.as_deref(), Some("524"), "官方 V3/V2 请求头 KG-TID=524");

            let pairs = query_pairs(&url);
            assert_eq!(pairs.get("appid").map(String::as_str), Some("1005"));
            assert_eq!(pairs.get("clientappid").map(String::as_str), Some("1005"));
            assert_eq!(pairs.get("clientver").map(String::as_str), Some("20489"));
            assert_eq!(pairs.get("infotype").map(String::as_str), Some("1"));
            assert_eq!(pairs.get("level_flag").map(String::as_str), Some("1"));
            assert_eq!(pairs.get("tone_flag").map(String::as_str), Some("1"));
            assert_eq!(pairs.get("tone_packet").map(String::as_str), Some("1"));
            assert_eq!(pairs.get("nameplate_flag").map(String::as_str), Some("1"));
            assert_eq!(pairs.get("fancy_flag").map(String::as_str), Some("1"));
            assert_eq!(pairs.get("kugouid").map(String::as_str), Some("10000001"));
            assert_eq!(
                pairs.get("clienttoken").map(String::as_str),
                Some("SECRET_TOKEN_VALUE")
            );
            assert!(!pairs.contains_key("busi_type"), "标准版 VIP 主查询不带 busi_type=concept");
            assert!(pairs.get("signature").map(|s| s.len() == 32).unwrap_or(false));
        }
    }

    #[test]
    fn standard_user_info_posts_v2_with_valid_body_signature_over_http() {
        let server = tiny_http::Server::http(("127.0.0.1", 0)).unwrap();
        let address = server.server_addr().to_ip().unwrap();
        let handle = std::thread::spawn(move || {
            let mut req = server.recv().expect("local fixture receives request");
            let url = req.url().to_string();
            let mut body = String::new();
            req.as_reader().read_to_string(&mut body).expect("read body");
            req.respond(tiny_http::Response::from_data(
                br#"{"status":1,"data":{"vip_type":6,"user_type":16,"svip_level":3,"svip_score":999}}"#.to_vec(),
            ))
            .expect("respond");
            (url, body)
        });
        let ctx = ctx_for(Platform::Standard);
        let q = sample_q();
        let mut opts = user_info_standard_v2_options(&q, &ctx);
        opts.base_url = Some(format!("http://{address}"));
        let res = ctx.send(&opts).expect("local fixture success");
        assert_eq!(res.status, 200);
        let (url, raw_body) = handle.join().unwrap();
        assert_eq!(url.split('?').next().unwrap(), "/v2/get_my_userinfo");

        let pairs = query_pairs(&url);
        assert_eq!(pairs.get("plat").map(String::as_str), Some("1"));
        assert_eq!(pairs.get("appid").map(String::as_str), Some("1005"));
        assert_eq!(pairs.get("clientver").map(String::as_str), Some("20489"));

        // 独立重算签名：MD5(salt + sorted(k=v no '&'，去掉 signature) + raw_body + salt)
        let mut kv: Vec<(&str, &str)> = pairs
            .iter()
            .filter(|(k, _)| k.as_str() != "signature")
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        kv.sort_by(|a, b| a.0.cmp(b.0));
        let mut concat = String::new();
        for (k, v) in kv {
            concat.push_str(k);
            concat.push('=');
            concat.push_str(v);
        }
        concat.push_str(&raw_body);
        let salt = ctx.identity.android_salt();
        let expect_sig = crate::crypto::md5_hex_str(&format!("{salt}{concat}{salt}"));
        assert_eq!(pairs.get("signature").map(String::as_str), Some(expect_sig.as_str()),
            "POST body 必须与实际发送字节一致地参与 MD5 签名");

        let sent_body: Value = serde_json::from_str(&raw_body).unwrap();
        assert_eq!(sent_body.as_object().unwrap().len(), 3);
        let ct: i64 = pairs["clienttime"].parse().unwrap();
        assert_eq!(
            sent_body["p"].as_str().unwrap(),
            rsa_pk_upper(&json!({ "clienttime": ct, "token": "SECRET_TOKEN_VALUE" }), Platform::Standard)
        );
    }

    #[test]
    fn standard_quality_rights_asset_masks_do_not_change_summary_contract() {
        let ctx = ctx_for(Platform::Standard);
        // user_type=0 但 vip_type=6，资产位 user_right_type=5（母带 bit0 + 全景声 bit2）
        let primary = json!({
            "status": 1,
            "data": {
                "vip_type": 6, "user_type": 0, "svip_level": 3, "svip_score": 2000,
                "vip_assets_expand_info": {"user_right_type": 5}
            }
        });
        let res = vip_detail_core(&ctx, move |_| ok_module(primary.clone())).unwrap();
        let body = res.body.to_json();
        assert_eq!(body["data"]["membership_summary"].as_object().unwrap().len(), 6);
        let qr = &body["data"]["quality_rights"];
        assert_eq!(qr["flags"]["svip_user_type_bit16"], false);
        assert_eq!(qr["flags"]["vip_type_eq_6"], true);
        assert_eq!(qr["vip_assets_user_right_type"], 5);
        assert_eq!(qr["tiers"]["viper_tape"]["account_eligible_hint"], true);
        assert_eq!(qr["tiers"]["viper_atmos"]["account_eligible_hint"], true);
        assert_eq!(qr["tiers"]["viper_atmos3"]["account_eligible_hint"], true);
        assert_eq!(qr["tiers"]["viper_clear"]["account_eligible_hint"], false);
        assert_eq!(qr["tiers"]["viper_hifi"]["account_eligible_hint"], false);
    }

    #[test]
    fn standard_quality_rights_reads_string_assets_and_fallback_sources() {
        let ctx = ctx_for(Platform::Standard);
        // 主响应缺 svip_score 触发后备，后备 data.vip_assets_expand_info 为 JSON 字符串且含超清 bit1
        let primary = json!({
            "status": 1,
            "data": {"vip_type": 6, "user_type": 0, "svip_level": 3, "svip_score": 0}
        });
        let fallback_detail = json!({
            "status": 1,
            "data": {"user_right_type_unused": 1, "vip_assets_expand_info": "{\"user_right_type\": 2}"}
        });
        let calls = Rc::new(RefCell::new(Vec::new()));
        let calls_in = Rc::clone(&calls);
        let res = vip_detail_core(&ctx, move |kind| {
            calls_in.borrow_mut().push(kind);
            match kind {
                VipUpstream::StandardVipV3 => ok_module(primary.clone()),
                VipUpstream::UserDetail => ok_module(fallback_detail.clone()),
                _ => ok_module(json!({"status": 1, "data": {}})),
            }
        })
        .unwrap();
        let body = res.body.to_json();
        assert_eq!(body["data"]["quality_rights"]["tiers"]["viper_clear"]["account_eligible_hint"], true);
        assert_eq!(body["data"]["quality_rights"]["tiers"]["viper_tape"]["account_eligible_hint"], false);
        // 不泄露或改写 membership_summary 6 字段
        assert_eq!(body["data"]["membership_summary"].as_object().unwrap().len(), 6);
    }

    #[test]
    fn lite_vip_detail_does_not_inject_standard_quality_rights() {
        let ctx = ctx_for(Platform::Lite);
        let res = vip_detail_core(&ctx, move |_| {
            ok_module(json!({
                "status": 1,
                "data": {"vip_type": 2, "m_type": 2, "user_type": 0}
            }))
        })
        .unwrap();
        let body = res.body.to_json();
        assert!(body["data"].get("quality_rights").is_none());
        assert_eq!(body["data"]["membership_summary"].as_object().unwrap().len(), 6);
    }
}
