//! kugou-api-core — 酷狗 API 协议内核（独立维护）。
//!
//! 从 md3Music 的 `kugou_api_server/rust` 拆出。本 crate 只负责：
//!  - 提供本地 HTTP 服务与路由（`server`）；
//!  - 请求签名 / 加密 / 上游调用（`request`、`helper`、`crypto`、`mss_http`）；
//!  - 酷狗上游各业务模块（`modules`）与网页登录协议（`login`）；
//!  - 设备身份缓存（`device`，由宿主传入 `data_dir`）。
//!
//! 不包含：JNI、C FFI、音频频谱、UI、账号存储。账号凭证（token/userid/vip_token）
//! 由调用方在每个请求里通过 cookie 或 Authorization 传入。
//!
//! 宿主嵌入示例见 md3Music 仓库的 `kugou_api_server/host`；独立运行见 `src/main.rs`。

pub mod cache;
pub mod concept;
pub mod config;
pub mod crypto;
pub mod device;
pub mod helper;
pub mod identity;
pub mod mss_http;
pub mod modules;
pub mod request;
pub mod server;
pub mod simulate;
pub mod util;
