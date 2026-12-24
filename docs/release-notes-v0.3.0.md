# kugou-api-core v0.3.0

> 本版本为 Rust 内核增加 **概念版（lite）/ 标准版（standard）双账号身份体系**：调用方可按请求选择身份；标准版走贴合上游的登录、续期与取流协议，用于在账号权益允许时上探 `viper_tape`（蝰蛇母带）等更高音质；标准版会话下停用概念版专属能力。

## 新增功能

- **双账号身份 Profile**
  - `lite`：`appid=3116` / `clientver=11440`，lite Android 盐、lite `signKey` 盐、lite RSA 公钥。
  - `standard`：`appid=1005` / `clientver=20489`，标准 Android 盐 `OIlwieks28dk2k092lksi2UIkp`、标准 `signKey` 盐 `57ae12eb6890223e355ccfcb74edf70d`、标准 RSA 公钥。
- **对外身份选择接口（按请求生效）**
  - 优先级：query `?identity=lite|standard` > 请求头 `X-Kugou-Platform: lite|standard` > cookie / Authorization `KUGOU_API_PLATFORM=lite|standard` > 缺省 `lite`。
  - 新增 `GET /identity` 查询当前解析到的身份与能力边界。
  - 所有响应新增 `X-Kugou-Identity` 响应头；身份切换时下发 `Set-Cookie: KUGOU_API_PLATFORM=<identity>`。
  - 显式传入非法 `identity` 返回 HTTP 400，不再静默回退。
- **标准版登录与续期**
  - 二维码取 key / 状态检查：`qrcode_txt` 使用标准版 appid=1005，QR check 使用 `appid=1005` 并保留 `dev`。
  - 手机验证码登录：标准版 `t1=0`、`t2=0`、`t3` 占位，不发 `dfid/dev/gitversion`，`key` 用标准 `signParamsKey`，`pk` 用标准 RSA 公钥。
  - 密码登录：标准版 `pk` 使用标准 RSA 公钥并携带 `dev`，请求层 appid/clientver/签名盐整体切换。
  - Token 续期：标准版 `p3` 使用标准 AES key/iv（`90b8382a...` / `f063102053fd75b8`），`t1=0`、`t2=0`、`t3` 占位，不带 `dev/gitversion`。
  - 设备列表、设备踢出、二维码授权同样按身份分支。
- **标准版取流**
  - `/song/url`（`/v5/url`）：标准版使用 `pid=2`、`page_id=151369488`，`key` 用标准 `signKey` 盐与 appid=1005；`ppage_id` 仍保持“仅显式传入才透传”，不恢复默认注入。
  - `/song/url/new`（`/v6/priv_url`）：标准版按上游走 `http://gateway.kugou.com` + `x-router: tracker.kugou.com`，`tracker_param.key` 使用 `appid=1005`，`pid` 保持 `"411"`。
  - 设备注册 `/register/dev`：标准版 `p` 字段使用标准 RSA 公钥。
- **常用业务模块身份化**
  - 权益查询 `/privilege/lite` 的 appid/clientver 随身份切换。
  - 用户详情、关注、听歌列表、资料修改、云盘列表/删除、已购歌曲/专辑、听歌等级、黑名单、听歌偏好等按 `ctx.identity` 选择 appid/clientver/RSA 公钥/签名参数。
- **概念版专属能力门控**
  - 标准版会话下，`/youth/*`（含签到会员 `/youth/day/vip` 等）、`/ai/free/*`、`/discovery/card/*`、`/listen/together/*`、`/newsong/recommend`、`/top/card/youth` 本地直接返回 HTTP 403：
    `{"status":0,"error_code":403,"errmsg":"该能力为概念版(lite)专属，当前账号身份为 standard，已停用","capability":"...","identity":"standard"}`。
- **更贴近上游的请求伪装**
  - 标准版默认 UA 使用 `Android15-1070-20489-46-0-DiscoveryDRADProtocol-wifi`，UA 内嵌版本号与本次请求 `clientver` 一致；手机验证码登录 UA 同样按身份 clientver 生成。
  - 请求层保持 `dfid/mid/clienttime/kg-rc/kg-thash/kg-rec/kg-rf` 等默认头与各模块 `x-router`。
- **测试与文档**
  - 新增身份解析、标准版请求签名、标准版续期密文、取流参数、概念能力门控单测，以及 `tests/identity_dual.rs` 本地 HTTP 集成测试。
  - 新增 [标准版 API 账号登录与取流评估](标准版API账号登录取流评估.md)、[标准版 Android / TV 身份调研](research/tv-standard-identity.md) 与本发行说明。

## 功能变更

- 默认身份仍为 `lite`（3116/11440），未显式选择身份时保持历史行为。
- `Ctx::send` 会把当前请求身份注入未显式指定身份的 `RequestOptions`，模块无需逐个传参即可让请求层使用正确的 appid/clientver/签名盐。
- 请求层 `RequestOptions` 新增 `identity` 字段及 `.identity(Platform)` builder；`standard_signature` 历史开关保持原语义（固定 1005/20789，供少数只认标准版的辅助端点使用）。
- `helper` 新增身份感知实现：`signature_android_params_with_salt` / `signature_android_params_for`、`sign_key_with_salt` / `sign_key_for`、`sign_params_key_with_salt` / `sign_params_key_for`；原有 `sign_key` / `sign_params_key` 保留为 lite 兼容包装。
- `crypto` 新增 `rsa_encrypt2_with_key`；原有 `rsa_encrypt2` 保留为 lite 公钥兼容包装。
- 缓存 key 改为包含身份（`host|id=<identity><url>`），同一 URL 在 lite/standard 下不再串缓存。
- CORS `Access-Control-Allow-Headers` 增加 `X-Kugou-Platform`。
- `/identity` 路由、身份解析与门控逻辑在 [src/identity.rs](../src/identity.rs)、[src/modules/identity_api.rs](../src/modules/identity_api.rs)、[src/server.rs](../src/server.rs) 中集中实现。
- 标准版 `/song/url/new` 与 `/register/dev` 为新增分支；lite 路径保持原有直连/密钥行为不变。

## 修复

- 修复标准版请求因复用 lite 盐 / lite `signKey` 盐 / lite RSA 公钥 / 旧 UA 导致的 `20006` 签名错误与身份不一致问题。
- 修复 `signKey` 计算中 userid 缺失时被当作字符串 `"undefined"` / `"null"` 参与 MD5 的问题，现与上游 JS `userid || 0` 对齐按 `"0"` 处理（涉及匿名或未携带 userid 的取流 `key`）。
- 修复同一 URL 在 lite 与 standard 身份间可能命中同一 apicache 条目的问题。
- 修复非法 `identity` 值被静默当作 lite 的问题，现返回 400 明确报错。
- 修复听歌等级查询在标准版身份下仍使用 lite appid/clientver、lite RSA 公钥与 lite UA 的问题。
- 修复用户详情/关注/听歌列表/资料修改/云盘/已购/黑名单/听歌偏好等接口在标准版身份下仍硬编码 lite 参数的问题。

## 破坏性更新

- **`modules::Ctx` 结构体新增必填字段 `identity: Platform`**：下游 Rust 代码若直接使用结构体字面量构造 `Ctx { ip, body_bytes }`，必须补上 `identity`（例如 `identity: kugou_api_core::identity::Platform::Lite`）；未更新将无法编译。
- **`RequestOptions` 新增公开字段 `identity: Option<Platform>`**：下游若直接构造 `RequestOptions { ... }` 字面量需补该字段；使用 `RequestOptions::new(...)` 与 builder 的代码不受影响。
- **`KUGOU_API_PLATFORM` cookie 从“仅注入、不生效”变为真实身份选择开关**：若下游此前在 Cookie 或 `Authorization` 中携带 `KUGOU_API_PLATFORM=standard`，本版本起会真正切到标准版请求；请确认配套 token 也是标准版签发，否则会触发 `20017/20018`。
- **标准版会话下概念版专属路由行为变更**：以前会继续尝试请求上游，现在本地直接返回 HTTP 403 与上述 JSON 错误体；依赖旧错误形态的调用方需更新。
- 缓存 key 格式变更，升级后旧缓存自然失效（内存缓存，重启即清空），无需迁移。
- 默认仍为 lite，故未选择身份的既有调用方行为保持不变；但标准版为新增身份体系，不承诺 lite 与 standard 的 token / `vip_token` / `t1` 可互换。

## 下游适配注意事项

1. **宿主（如 md3Music）按身份隔离凭证**：标准版登录返回的 `token/userid/vip_type/vip_token/t1` 只能用于 `identity=standard` 的请求；lite 凭证只能用于 lite 请求。建议凭证存储增加 `identity` 标签，切账号时整套替换，禁止拼接两套身份的 `token`/`vip_token`/`mid`。
2. **每个请求显式传身份**：可通过 `?identity=standard`、请求头 `X-Kugou-Platform: standard`，或在 `Authorization` 中追加 `KUGOU_API_PLATFORM=standard`。服务端虽会下发 `Set-Cookie: KUGOU_API_PLATFORM=...`，但 Dio/自建 HTTP 客户端若未启用 cookie jar，需自行保存并回传。
3. **登录入口成对选择身份**：`/login/qr/key`、`/login/qr/check`、`/login`、`/login/cellphone`、`/login/token` 均按请求身份走标准版或 lite 分支；不要用 lite 方式登录却用 standard 取流，反之亦然。
4. **UI 隐藏/禁用概念版专属能力**：标准版身份下 `/youth/*`、`/ai/free/*`、`/discovery/card/*`、`/listen/together/*`、`/newsong/recommend`、`/top/card/youth` 会返回 403；宿主应根据 `/identity` 的 `concept_only_enabled=false` 或响应 `capability` 隐藏签到会员、AI 免费听、概念版发现卡片、一起听等入口。
5. **音质权益不因切换身份而增加**：标准版可上探 `viper_tape`，但上游权益规则显示 `viper_tape/viper_clear/viper_atmos` 需要超级 VIP（`suvip`），概念版 VIP / TV 会员不等于 `suvip`；取流前请以权益接口 `exists/obtainable/require_vip_type` 为准，不要伪造 `vip_type`/`priv_vip_type`/`vip_token`。`viper_tape` 可能返回需转码的源流，播放/下载前需验证可播性。
6. **标准版风控更严格**：请保持稳定的 `dfid/mid/uuid`（`device_info.json`）与 `dfid/mid/clienttime/kg-*` 请求头；不要高频切换身份或每次随机设备。上游开源实现的 `t1=0/t2=0` 仅为兼容形态，并非官方 `libj.so` 指纹；请使用测试账号小流量验证，不要用主账号压测。
7. **未验证项如实告知**：标准版 `/song/url` 已通过匿名实网探针验证协议被接受；标准版 `/song/url/new`（`/v6/priv_url`）按上游接入但尚未用真实超级 VIP 账号验证；公开渠道没有可靠的官方 TV 版 appid/clientver，故未新增 TV 身份。使用标准版高音质前建议先做同账号 A/B 验证。
8. **Rust 嵌入方**：更新 `Ctx`/`RequestOptions` 字面量构造；需要按身份选择时使用 `Platform::Lite` / `Platform::Standard`；可在 CORS 允许头中加入 `X-Kugou-Platform`；如需编程式查询当前身份可调用 `/identity` 或读取 `X-Kugou-Identity` 响应头。

## 验证

- `cargo test` 全部通过：
  - lib：46 passed
  - `comment_send`：19 passed
  - `identity_dual`：1 passed
  - `quality_kernel`：13 passed
  - `smoke`：65 passed，6 ignored（实网/凭证探针）
  - `userid_overflow`：6 passed
  - `userid_parse_lint`：2 passed
- 本地实网匿名探针：`GET /identity?identity=standard` 正确返回 standard/1005/20489；`/song/url?identity=standard` 获得上游正常响应；`/youth/day/vip?identity=standard` 返回本地 403 门控。
- 未做真实账号登录与超级 VIP 母带端到端验证；相关验证清单见 [标准版 API 账号登录与取流评估](标准版API账号登录取流评估.md) 与 [TV/标准版身份调研](research/tv-standard-identity.md)。
