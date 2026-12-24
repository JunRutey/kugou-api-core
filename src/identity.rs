//! 双账号身份（概念版 lite / 标准版 standard）。
//!
//! 两套身份并行存在，由调用方按请求选择：
//!  1. query 参数 `identity=lite|standard`（最高优先级）
//!  2. 请求头 `X-Kugou-Platform: lite|standard`
//!  3. cookie `KUGOU_API_PLATFORM=lite|standard`（也可经 Authorization 头携带）
//!  4. 缺省为 lite（保持历史行为）
//!
//! 身份决定请求层的 appid/clientver、Android 签名盐、`signKey` 盐、
//! `signParamsKey` 盐与 RSA 公钥。登录、续期、取流等显式构造密钥/参数的
//! 模块必须读取 `ctx.identity`，不要写死概念版常量。

use serde_json::Value;

/// 概念版（本仓库历史默认身份）。
pub const LITE_APP_ID: &str = "3116";
pub const LITE_CLIENT_VER: &str = "11440";
/// 标准版（上游 KuGouMusicApi 默认身份）。
pub const STANDARD_APP_ID: &str = "1005";
pub const STANDARD_CLIENT_VER: &str = "20489";

/// Android 请求签名盐（标准版/概念版不同）。
pub const LITE_ANDROID_SALT: &str = "LnT6xpN3khm36zse0QzvmgTZ3waWdRSA";
pub const STANDARD_ANDROID_SALT: &str = "OIlwieks28dk2k092lksi2UIkp";
/// `/v5/url` 的 `key` 派生盐（标准版/概念版不同）。
pub const LITE_SIGN_KEY_SALT: &str = "185672dd44712f60bb1736df5a377e82";
pub const STANDARD_SIGN_KEY_SALT: &str = "57ae12eb6890223e355ccfcb74edf70d";

/// 标准版 `signParamsKey` 固定使用的 appid/clientver（上游 `sign_params_key_standard`）。
pub const STANDARD_SIGN_PARAMS_CLIENT_VER: &str = "20489";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Platform {
    /// 酷狗概念版（lite）：appid=3116 / clientver=11440。
    Lite,
    /// 酷狗音乐标准版：appid=1005 / clientver=20489。
    Standard,
}

impl Default for Platform {
    fn default() -> Self {
        Self::Lite
    }
}

impl Platform {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lite => "lite",
            Self::Standard => "standard",
        }
    }

    /// 宽松解析身份别名；无法识别返回 None（调用方决定报错还是回退）。
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "lite" | "concept" | "youth" | "3116" => Some(Self::Lite),
            "standard" | "std" | "normal" | "1005" => Some(Self::Standard),
            _ => None,
        }
    }

    pub fn appid(self) -> &'static str {
        match self {
            Self::Lite => LITE_APP_ID,
            Self::Standard => STANDARD_APP_ID,
        }
    }

    pub fn clientver(self) -> &'static str {
        match self {
            Self::Lite => LITE_CLIENT_VER,
            Self::Standard => STANDARD_CLIENT_VER,
        }
    }

    pub fn appid_num(self) -> i64 {
        self.appid().parse().unwrap_or(3116)
    }

    pub fn clientver_num(self) -> i64 {
        self.clientver().parse().unwrap_or(11440)
    }

    /// Android 请求签名盐。
    pub fn android_salt(self) -> &'static str {
        match self {
            Self::Lite => LITE_ANDROID_SALT,
            Self::Standard => STANDARD_ANDROID_SALT,
        }
    }

    /// `/v5/url` 的 `key` 派生盐（`signKey`）。
    pub fn sign_key_salt(self) -> &'static str {
        match self {
            Self::Lite => LITE_SIGN_KEY_SALT,
            Self::Standard => STANDARD_SIGN_KEY_SALT,
        }
    }

    /// `signParamsKey` 盐（与 Android 签名盐相同）。
    pub fn sign_params_key_salt(self) -> &'static str {
        self.android_salt()
    }

    /// 登录/续期/设备注册等 `pk`/`p` 字段使用的 RSA 公钥。
    pub fn rsa_public_key(self) -> &'static str {
        match self {
            Self::Lite => crate::crypto::PUBLIC_LITE_RAS_KEY,
            Self::Standard => crate::crypto::PUBLIC_RAS_KEY,
        }
    }

    /// 该身份是否允许概念版专属能力（签到会员、AI 免费听、概念版发现卡片等）。
    pub fn allows_concept_only(self) -> bool {
        matches!(self, Self::Lite)
    }

    /// 概念版最高常规档位为 HiFi（`high`）；标准版可上探至蝰蛇母带（`viper_tape`）。
    /// 这里只是能力提示，实际可获取档位仍由上游权益与歌曲资源决定。
    pub fn max_quality_hint(self) -> &'static str {
        match self {
            Self::Lite => "high",
            Self::Standard => "viper_tape",
        }
    }
}

/// 从合并后的 query/cookie 对象解析身份（不含请求头）。
pub fn resolve_from_query(q: &Value) -> Platform {
    if let Some(raw) = q.get("identity").and_then(Value::as_str) {
        if let Some(p) = Platform::parse(raw) {
            return p;
        }
    }
    if let Some(raw) = q
        .get("cookie")
        .and_then(|c| c.get("KUGOU_API_PLATFORM"))
        .and_then(Value::as_str)
    {
        if let Some(p) = Platform::parse(raw) {
            return p;
        }
    }
    Platform::Lite
}

/// 完整解析：query `identity` > 请求头 `X-Kugou-Platform` > cookie > 默认 lite。
pub fn resolve_from_parts(q: &Value, platform_header: Option<&str>) -> Platform {
    if let Some(raw) = q.get("identity").and_then(Value::as_str) {
        if let Some(p) = Platform::parse(raw) {
            return p;
        }
    }
    if let Some(raw) = platform_header {
        if let Some(p) = Platform::parse(raw) {
            return p;
        }
    }
    if let Some(raw) = q
        .get("cookie")
        .and_then(|c| c.get("KUGOU_API_PLATFORM"))
        .and_then(Value::as_str)
    {
        if let Some(p) = Platform::parse(raw) {
            return p;
        }
    }
    Platform::Lite
}

/// 标准版身份下应停用的概念版专属能力（按路由前缀/精确匹配）。
///
/// 返回 `Some(capability)` 表示该路由属于概念版专属能力，应在标准版会话下
/// 直接拒绝而不是继续用标准版 token 去请求概念版端点。
pub fn concept_only_capability(path: &str) -> Option<&'static str> {
    if path == "/top/card/youth" {
        return Some("top/card/youth");
    }
    const PREFIXES: &[(&str, &str)] = &[
        ("/youth/", "youth"),
        ("/ai/free/", "ai/free"),
        ("/discovery/card/", "discovery/card"),
        ("/listen/together/", "listen/together"),
        ("/newsong/recommend", "newsong/recommend"),
    ];
    for (prefix, name) in PREFIXES {
        if path.starts_with(prefix) {
            return Some(name);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parse_aliases_and_defaults() {
        assert_eq!(Platform::parse("standard"), Some(Platform::Standard));
        assert_eq!(Platform::parse(" STD "), Some(Platform::Standard));
        assert_eq!(Platform::parse("1005"), Some(Platform::Standard));
        assert_eq!(Platform::parse("lite"), Some(Platform::Lite));
        assert_eq!(Platform::parse("concept"), Some(Platform::Lite));
        assert_eq!(Platform::parse("3116"), Some(Platform::Lite));
        assert_eq!(Platform::parse("unknown"), None);
        assert_eq!(Platform::default(), Platform::Lite);
    }

    #[test]
    fn resolution_priority_query_header_cookie_default() {
        let q_cookie_std = json!({ "cookie": { "KUGOU_API_PLATFORM": "standard" } });
        assert_eq!(resolve_from_parts(&q_cookie_std, None), Platform::Standard);
        assert_eq!(resolve_from_parts(&q_cookie_std, Some("lite")), Platform::Lite);
        let q_query = json!({ "identity": "standard", "cookie": { "KUGOU_API_PLATFORM": "lite" } });
        assert_eq!(resolve_from_parts(&q_query, Some("lite")), Platform::Standard);
        assert_eq!(resolve_from_parts(&json!({}), None), Platform::Lite);
    }

    #[test]
    fn profile_constants_match_upstream() {
        assert_eq!(Platform::Lite.appid(), "3116");
        assert_eq!(Platform::Lite.clientver(), "11440");
        assert_eq!(Platform::Standard.appid(), "1005");
        assert_eq!(Platform::Standard.clientver(), "20489");
        assert_eq!(Platform::Standard.sign_key_salt(), "57ae12eb6890223e355ccfcb74edf70d");
        assert_eq!(Platform::Standard.android_salt(), "OIlwieks28dk2k092lksi2UIkp");
        assert!(Platform::Standard.rsa_public_key().contains("MIGfMA0GCSqGSIb3DQEBAQUAA4GNADCBiQKBgQDIAG7Q"));
        assert!(Platform::Lite.rsa_public_key().contains("MIGfMA0GCSqGSIb3DQEBAQUAA4GNADCBiQKBgQDECi0N"));
    }

    #[test]
    fn concept_only_capabilities_are_classified() {
        assert_eq!(concept_only_capability("/youth/day/vip"), Some("youth"));
        assert_eq!(concept_only_capability("/youth/vip"), Some("youth"));
        assert_eq!(concept_only_capability("/ai/free/config"), Some("ai/free"));
        assert_eq!(concept_only_capability("/discovery/card/recommend"), Some("discovery/card"));
        assert_eq!(concept_only_capability("/top/card/youth"), Some("top/card/youth"));
        assert_eq!(concept_only_capability("/listen/together/room"), Some("listen/together"));
        assert_eq!(concept_only_capability("/newsong/recommend"), Some("newsong/recommend"));
        assert_eq!(concept_only_capability("/song/url"), None);
        assert_eq!(concept_only_capability("/song/url/new"), None);
        assert_eq!(concept_only_capability("/login/qr/key"), None);
        assert_eq!(concept_only_capability("/user/detail"), None);
        assert_eq!(concept_only_capability("/brush"), None);
    }
}
