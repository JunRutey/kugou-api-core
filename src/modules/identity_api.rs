//! `/identity`：返回当前请求选择的账号身份与能力边界。

use crate::modules::Ctx;
use crate::request::{BodyValue, ModuleResponse};
use serde_json::json;
use std::collections::HashMap;

pub fn handle(_q: &serde_json::Value, ctx: &Ctx) -> Result<ModuleResponse, ModuleResponse> {
    let identity = ctx.identity;
    let body = json!({
        "status": 1,
        "identity": identity.as_str(),
        "appid": identity.appid(),
        "clientver": identity.clientver(),
        "concept_only_enabled": identity.allows_concept_only(),
        "max_quality_hint": identity.max_quality_hint(),
        "select": {
            "query": "identity=lite|standard",
            "header": "X-Kugou-Platform: lite|standard",
            "cookie": "KUGOU_API_PLATFORM=lite|standard",
        },
    });
    Ok(ModuleResponse {
        status: 200,
        body: BodyValue::Json(body),
        cookie: Vec::new(),
        headers: HashMap::new(),
    })
}
