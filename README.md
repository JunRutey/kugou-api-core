# kugou-api-core

从 [md3Music](https://github.com/JunRutey/md3Music) 的 `kugou_api_server/rust` 拆出的**独立 Rust 内核仓库**，只维护酷狗 API 协议与本地 HTTP 服务。

## 范围

包含：

- `src/server.rs`：本地 HTTP 服务（只绑定 `127.0.0.1`，默认随机端口）。
- `src/request.rs`、`helper.rs`、`crypto.rs`、`mss_http.rs`：请求签名、加解密、上游转发。
- `src/modules/`：酷狗业务端点（搜索、取流、登录、歌单、用户、听歌上报等）。
- `src/concept.rs`、`device.rs`、`simulate.rs`、`util.rs`、`cache.rs`：概念版端点契约、设备身份缓存（`data_dir/device_info.json`）、设备指纹与工具。

**不包含**（留在 md3Music，与酷狗协议无关或属于特定宿主）：

- JNI 导出符号、C FFI 启动函数（在 md3Music 的 `kugou_api_server/host` 薄桥接层）。
- 音频 FFT 频谱（`spectrum.rs`，已迁回 md3Music 宿主层）。
- UI、Flutter 代码、账号凭证持久化（token/userid/vip_token 由调用方按请求传入）。

## 身份

默认请求身份是**酷狗概念版（`platform=lite`）**：`appid=3116`、`clientver=11440`，签名使用 lite 盐。部分辅助端点（动态封面、刷刷 feed、综合搜索等）显式使用标准版 `appid=1005` 身份，属于上游接口要求。取流路径 `/song/url/new`（`/v6/priv_url`）与 `/song/url`（`/v5/url`）均属于概念版身份体系。

## 构建与测试

```bash
cargo build --release
cargo test
```

本仓库自身产出 `rlib` 与可执行文件 `kugou-api-core`（`cargo run --release -- --help`）。应用使用的动态库（`libkugou_server.so` / `kugou_server.dll`）由宿主桥接层链接本 crate 后产出，不在本仓库内。

## 独立运行（CLI）

```bash
cargo run --release -- --port 0 --data-dir ./data
# 或
./target/release/kugou-api-core --port 18666 --data-dir ~/.local/share/kugou-api-core
```

启动后监听 `http://127.0.0.1:<port>`，按 md3Music `lib/services/kugou_api/kugou_endpoints.dart` 的路径调用。账号凭证通过每个请求的 cookie 或 Authorization 头传入；不要在命令行参数中写 token。按 `Ctrl+C` 退出。

## 来源与许可

- 本仓库由 md3Music 的 `kugou_api_server/rust` 目录拆分而来（2026-12-24），保留原有源码与测试文件；拆出后与原应用仓库独立发版。
- 协议实现参考了 [MakcRe/KuGouMusicApi](https://github.com/MakcRe/KuGouMusicApi) 的 Node 实现。
- 许可证：GNU Affero General Public License v3.0，见 `LICENSE`。

> 第三方接口可能随上游升级而变化；升级协议请同步更新测试。
