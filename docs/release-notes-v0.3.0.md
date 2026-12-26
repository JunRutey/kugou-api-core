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
- **HiFi 以上与蝰蛇音质/权益扩展（Player V22.0.0 静态逆向落地）**
  - `quality::SPECS` 新增 `viper_hifi`（`type_id=53`）与 `viper_atmos3`（`type_id=99`），全档位补充官方 `type_id` 字段；`320` label 对齐 `高品音质`、`super` label 记为 `Hi-Res(super)`（与 `high` 官方中文 label 同名，故保留区分）。`QUALITIES`（`/v6/priv_url` 9 档下标契约数组）保持不变。
  - `normalize_code` 识别 `viper_hifi`/`viper_atmos3` 及省流变体 `viper_clear2`（家族归一 `viper_clear`，但 `quality_info.requested` 保留精确 `viper_clear2` 原串）；`quality_info` 新增 `type_id` 与 `requires_client_dsp` 字段。
  - `/song/url`（`/v5/url`）新增可选参数 `usable_quality`（显式数值优先）/`usable_quality_auto=1`（自动映射官方数值 type）与 `quality_demotion=1`（传字符串 `"1"`），默认均不发送以保持兼容；抽出 `build_song_url_options` 与 `apply_song_url_response`。
  - 新增纯函数 `official_fallback_chain`（官方回退图静态展开：母带↔超清互备到蝰蛇HiFi，全景声3.0→全景声→super）、`extract_quality_hash` / `official_quality_candidates`（兼容蛇形与驼峰哈希键，严格区分 `hash_flac`/`sqHash` 与 `hash_super`/`hashSuper`）。默认保守 `fallback_chain` 不变。
  - `/user/vip/detail` 在 `identity=standard` 时于 `data` 平级追加 `quality_rights`（`membership_summary` 仍严格 6 字段，`lite` 不注入）：解析 `user_type`/`vip_type`/`m_type` 及 `vip_assets_expand_info.user_right_type`，按官方 `QualityFeeUtils.B/D` 输出 tier 门槛与账号侧 `account_eligible_hint`（tier 3 看 `user_type&16`；资产兜底需 `vip_type==6` 且位 1/2/4 对应母带/超清/全景声含3.0，`viper_hifi` 无资产兜底）。
  - `/privilege/lite` 上游 `qualities` 增加 `viper_hifi`/`viper_atmos3`，`quality_capabilities` 选项新增 `type_id`、`default_listen_gate`、`requires_client_dsp` 并识别这两档（仍为 `downloadable=false` 仅诊断）。研究报告见 [标准版 HiFi 以上与蝰蛇音效播放链路报告](research/player-v22-hifi-viper-quality-playback.md)。
- **标准版取流**
  - `/song/url`（`/v5/url`）：标准版使用 `pid=2`、`page_id=151369488`、`pidversion=3001`，`key` 用标准 `signKey` 盐与 appid=1005（与 Player 22.0.0 `UrlRequestor` 付费取流公式一致），`version`/`clientver` 由硬编码 `11430` 修正为身份的 `clientver`（标准版 20489，概念版仍 11430）；`ppage_id` 仍保持“仅显式传入才透传”，不恢复默认注入。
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

- 修复 `/user/vip/detail` 未按身份给出规范化会员状态、宿主误把 `vip_type`（类型码）当等级的问题：
  - 上游 `data` 原始字段（`vip_type`、`user_type`、`svip_level`、`svip_score`、`busi_vip[]`、`su_vip_*` 等）**原样保留**，不伪造 `vip_level`；仅在 `data.membership_summary` 输出按 `ctx.identity` 计算的规范化结果：`identity`、`is_member`、`member_type`（`none`/`vip`/`suvip`）、`level`（正整数或 `null`）、`growth_score`（正整数或 `null`）、`level_source`。
  - `vip_type` 是会员类型码而非等级（`vip_type=6` 视为超级 VIP `suvip`，绝不输出 `level=6`）；`user_type & 16 != 0` 同样判定为 `suvip`。`level` 为 0/缺失/非会员时输出 `null`，不产生 `SVIP 0`。`busi_vip[]` 为概念版业务线（`tvip`/`svip`），standard 下不用它判定主站会员。
  - `svip_level`/`svip_score` 口径按 `identity` 区分：`lite` 下为概念版成长等级/积分（公开文档口径，对应概念版 `vip` 而非 `suvip`）；`standard` 下为主站会员等级/成长值口径（SVIP3 预期 `svip_level=3`），**标准版 SVIP3 实抓确认前不要与概念版口径互称**。
  - 查询身份（按官方 Player 22.0.0 APK 静态逆向修正，证据见 [双 APK 工作链路逆向报告](research/kugou-apk-v22-tv-chain-analysis.md)）：lite 保持 `/v1/get_union_vip?busi_type=concept` 不变且不触发后备；standard **不再使用 `get_union_vip`（V22 全包无此端点）**，主查官方默认 V3 `GET https://gateway.kugou.com/vipos/v1/vip_info/detail/query`（Header `KG-TID: 524`，参数 `kugouid/clientappid=1005/clienttoken/clientver/infotype=1/level_flag=1/tone_flag=1/tone_packet=1/nameplate_flag=1/fancy_flag=1` + Android 签名）。V3 网络/HTTP/业务失败或无 `data` 对象时回退官方 V2 `GET https://gateway.kugou.com/vip/user/vipinfoV2` 作为主响应；仍缺 `svip_level`/`svip_score` 时再依次用 `/v3/get_my_info`（`/user/detail`）和 `/user/info` 补齐 summary（`level_source` 形如 `user_detail.svip_level` / `user_info.vipinfo.svip_level`），不改写原始字段，后备失败不影响主响应。
  - 规范化判定兼容 `data` 顶层与 `data.vipinfo` 嵌套（官方 `gr3/m0.e0` 与 `g0` 两种读取层级）；`user_type & 16` 或 `vip_type=6` → `suvip`，`vip_type in 1..=4` / `m_type in 1..=4` / `is_vip=1` / `user_type & 8` → `vip`，**`vip_type=5` 按官方 `gn5/o.f` 规则排除为 `none`**；非会员即使有残留 `svip_level` 也不输出 `level`。
  - 路由 `/user/info` 按身份分流：`standard` 改走官方 `GetUserInfoProtocol` 的 `POST https://relationuser.kugou.com/v2/get_my_userinfo`（query `plat=1` + 秒级 `clienttime` + 含 body 签名；body 仅 `userid`/`p`/`source=0`，`p` 内为同一秒级 `clienttime` + `token` 的标准 RSA raw NOPADDING 加密）；`lite` 保持原 `POST http://relation.user.kugou.com/v1/get_my_userinfo` 不变。返回含手机号等敏感信息，调用方需妥善保护。
  - 字段契约详情见 [README - `/user/vip/detail` 会员字段契约与 `membership_summary`](../README.md#uservipdetail-会员字段契约与-membership_summary)。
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
7. **未验证项如实告知**：标准版 `/song/url` 已通过匿名实网探针验证协议被接受；标准版 `/song/url/new`（`/v6/priv_url`）按上游接入但尚未用真实超级 VIP 账号验证。官方 TV APK（v2.1.2）静态逆向已确认 TV 独立身份 `appid=3447`（官网包 `clientver=10300`、独立盐与公钥），与 standard `1005` 不同体系，故未并入 standard；如需 TV 取流链路（`/v2/displaycar/songurl` 等）须另立 TV 身份。使用标准版高音质前建议先做同账号 A/B 验证。
8. **Rust 嵌入方**：更新 `Ctx`/`RequestOptions` 字面量构造；需要按身份选择时使用 `Platform::Lite` / `Platform::Standard`；可在 CORS 允许头中加入 `X-Kugou-Platform`；如需编程式查询当前身份可调用 `/identity` 或读取 `X-Kugou-Identity` 响应头。
9. **`/user/vip/detail` 消费方（宿主 md3Music 必改）**：不要再写 `vip_level ?? vip_type`（上游无 `vip_level`，回退会把类型码 6 当成“VIP 6”），也不要用 `busi_vip[]` 判断 standard 的 SVIP 状态。改为读取 `data.membership_summary`：等级文案由宿主按 `member_type`/`level` 生成（如 `level` 非空时 `SVIP <level>`，`level` 为 `null` 时显示“暂无数据/未开通”），并保留 `vip_type`/`svip_level`/`svip_score` 原始字段兼容其它用途；调用时按当前账号身份传 `?identity=standard|lite` 并隔离 token/vip_token 凭证。

## 验证

- `cargo test` 全部通过（`user.rs::vip_detail_tests` 扩充至 18 个单测，覆盖 standard V3 fixture 与 SVIP3 原始字段保留、V3→V2 主响应回退与双失败保留 V3、`vip_type=5` 排除、`vip_type=1..=4` 普通 VIP 与 `user_type` 位掩码、`vipinfo` 嵌套读取与 `level_source` 前缀、非会员/`level=0` 为 null、lite 不回退、standard 后备链与原始字段保留、同 userid 身份切换隔离、`/user/info` V2 报文构造与 RSA 时间戳一致性、V3/V2 `/user/info` 本地 HTTP query/header/body 签名契约，以及 `quality_rights` 资产位掩码/后备 JSON 字符串解析/Lite 不注入且 summary 恒为 6 字段）：
  - lib：70 passed（新增 quality 回退/哈希/权益矩阵单测与 `/song/url` opt-in 参数及本地 HTTP 验参测试）
  - `comment_send`：19 passed
  - `identity_dual`：2 passed
  - `quality_kernel`：15 passed
  - `smoke`：65 passed，7 ignored（实网/凭证探针，含 `user_vip_detail_dual_live_probe`）
  - `userid_overflow`：6 passed
  - `userid_parse_lint`：2 passed
- 本地实网匿名探针：`GET /identity?identity=standard` 正确返回 standard/1005/20489；`/song/url?identity=standard` 获得上游正常响应；`/youth/day/vip?identity=standard` 返回本地 403 门控。
- **未做真实标准版 SVIP3 / 概念版账号实网抓取**：当前沙箱无真实账号凭证，`tests/fixtures/user_vip_detail_*.json` 为公开 Issue #179 结构设定的脱敏样例，`tests/fixtures/vip_info_detail_v3_standard_sample.json` 为按官方 `m$b`/`m$c` 逆向结构编写的合成脱敏样例。standard `/user/vip/detail` 已改走官方 V3→V2 主链路，`/user/info` standard 已改走官方 V2，均待真实 token 运行 `user_vip_detail_dual_live_probe` 实网确认上游实际返回（含 `clientver=20489` 与官方 22.0.0 `versionCode=22009` 差异是否触发风控/版本校验）。标准版 `/song/url/new`（`/v6/priv_url`）同样尚未用真实超级 VIP 账号验证。详见 [标准版 API 账号登录与取流评估](标准版API账号登录取流评估.md)、[TV/标准版身份调研](research/tv-standard-identity.md) 与 [Player 22.0.0 / TV 2.1.2 双 APK 工作链路逆向报告](research/kugou-apk-v22-tv-chain-analysis.md)。
