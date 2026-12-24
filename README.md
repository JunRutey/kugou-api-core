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

默认请求身份是**酷狗概念版（`platform=lite`）**：`appid=3116`、`clientver=11440`，签名使用 lite 盐。部分辅助端点（动态封面、刷刷 feed、综合搜索等）显式使用标准版 `appid=1005` 身份，属于上游接口要求。

### 双账号身份（lite / standard）

内核同时支持两套完整账号身份，由调用方**按请求**选择：

| 选择方式 | 示例 | 优先级 |
| --- | --- | --- |
| query 参数 | `?identity=standard` 或 `?identity=lite` | 最高 |
| 请求头 | `X-Kugou-Platform: standard` | 次之 |
| cookie / Authorization | `KUGOU_API_PLATFORM=standard`（可写在 Cookie 或 `Authorization: token=...; KUGOU_API_PLATFORM=standard`） | 再次 |
| 缺省 | 不传则 `lite`（保持历史行为） | 最低 |

`GET /identity` 可查询当前请求解析到的身份与能力边界（返回 `identity/appid/clientver/concept_only_enabled/max_quality_hint`）；所有响应都带 `X-Kugou-Identity` 头，身份切换时同时下发 `Set-Cookie: KUGOU_API_PLATFORM=<identity>`。

- **lite（概念版）**：`appid=3116`、`clientver=11440`，lite 盐 / lite `signKey` 盐 / lite RSA 公钥；保留全部概念版专属能力（签到会员 `/youth/*`、AI 免费听 `/ai/free/*`、概念版发现卡片 `/discovery/card/*`、一起听 `/listen/together/*`、概念新歌速递 `/newsong/recommend` 等）。
- **standard（标准版 Android）**：`appid=1005`、`clientver=20489`，标准 Android 盐 `OIlwieks28dk2k092lksi2UIkp`、标准 `signKey` 盐 `57ae12eb6890223e355ccfcb74edf70d`、标准 RSA 公钥；请求层 UA 随身份使用 `Android15-1070-20489-46-0-DiscoveryDRADProtocol-wifi`。登录（二维码/手机验证码/密码/token 续期）、设备注册、`/song/url`（`pid=2/page_id=151369488`）与 `/song/url/new`（`gateway.kugou.com` + `x-router: tracker.kugou.com`，tracker key 使用 appid=1005）均按标准版协议构造。
- **标准版会话下停用概念版专属能力**：命中上述概念版专属路由时本地直接返回 HTTP 403 与 `{"status":0,"error_code":403,"capability":"...","identity":"standard"}`，不会拿标准版 token 去请求概念版端点。
- **能力提示**：标准版可上探 `viper_tape`（蝰蛇母带）；概念版最高常规档位为 `high`（HiFi）。实际能否取到仍由账号会员权益（母带需超级 VIP）与歌曲资源决定，切换身份不会绕过权益校验。

> 注意：标准版更严格的风控依赖稳定设备档案与真实客户端指纹；本内核沿用既有持久化设备身份（`device_info.json`）并保持 `dfid/mid/clienttime/kg-*` 请求头与上游一致。上游参考实现的标准版登录 `t1=0/t2=0` 属开源兼容形态，并非官方 `libj.so` 生成的真实指纹；未做真机抓包前不要宣称可完全规避风控。`/v6/priv_url` 的标准版路径按上游实现接入但尚未用真实超级 VIP 账号验证；公开渠道也没有可核实的官方 TV 版 appid/clientver，故未新增 TV 身份（详见 `docs/research/tv-standard-identity.md`）。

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
