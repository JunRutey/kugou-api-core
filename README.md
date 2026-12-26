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
- **standard（标准版 Android）**：`appid=1005`、`clientver=20489`，标准 Android 盐 `OIlwieks28dk2k092lksi2UIkp`、标准 `signKey` 盐 `57ae12eb6890223e355ccfcb74edf70d`、标准 RSA 公钥；请求层 UA 随身份使用 `Android15-1070-20489-46-0-DiscoveryDRADProtocol-wifi`。登录（二维码/手机验证码/密码/token 续期）、设备注册、`/song/url`（`pid=2/page_id=151369488/pidversion=3001`，`version` 与 `clientver` 均等于身份的 `clientver=20489`）与 `/song/url/new`（`gateway.kugou.com` + `x-router: tracker.kugou.com`，tracker key 使用 appid=1005）均按标准版协议构造。官方 Player 22.0.0 的 `version` 取自 `clientver`（即 APK `versionCode=22009`），内核沿用开源生态已验证的 `clientver=20489` 档案，未全局改成 22009。
- **标准版会话下停用概念版专属能力**：命中上述概念版专属路由时本地直接返回 HTTP 403 与 `{"status":0,"error_code":403,"capability":"...","identity":"standard"}`，不会拿标准版 token 去请求概念版端点。
- **能力提示**：标准版可上探 `viper_tape`（蝰蛇母带）；概念版最高常规档位为 `high`（HiFi）。实际能否取到仍由账号会员权益（母带需超级 VIP）与歌曲资源决定，切换身份不会绕过权益校验。

> 注意：标准版更严格的风控依赖稳定设备档案与真实客户端指纹；本内核沿用既有持久化设备身份（`device_info.json`）并保持 `dfid/mid/clienttime/kg-*` 请求头与上游一致。上游参考实现的标准版登录 `t1=0/t2=0` 属开源兼容形态，并非官方 `libj.so` 生成的真实指纹；未做真机抓包前不要宣称可完全规避风控。`/v6/priv_url` 的标准版路径按上游实现接入但尚未用真实超级 VIP 账号验证。官方 TV APK（v2.1.2）静态逆向已确认独立 TV 身份（`appid=3447`、独立盐/公钥、官网包 `clientver=10300`），与 standard `1005` 不通用，因此未并入现有 standard 身份（详见 `docs/research/kugou-apk-v22-tv-chain-analysis.md` 与 `docs/research/tv-standard-identity.md` 补记）。

## `/user/vip/detail` 会员字段契约与 `membership_summary`

`/user/vip/detail` 的主查询上游按身份分流，签名、appid/clientver、盐与 UA 均随 `ctx.identity`（`?identity=standard|lite` 等选择方式同上）切换。响应的**原始字段全部原样保留**（不覆盖、不改名、不伪造 `vip_level`），并在 `data` 下追加规范化块 `membership_summary`。

### 原始字段语义（勿混用）

| 字段 | 语义 | 注意 |
| --- | --- | --- |
| `data.vip_type` | 主站会员**类型码**，不是等级 | 官方 `gn5/o`/`gn5/n`：`6` 为超级 VIP 专用类型码（`suvip`），`1..=4` 为普通 VIP，`5` 被官方会员判定明确排除；内核也绝不据此输出 `level=6` |
| `data.user_type` | 用户类型位掩码 | 官方 `vippage/b2`：`user_type & 16 != 0` 为 `superSVIP`（超级 VIP，优先），`user_type & 8 != 0` 为 `sVIP`（普通音乐会员） |
| `data.svip_level` / `data.svip_score` | 等级 / 成长值（积分） | **口径随身份不同**：`standard` 下官方 Player 22.0.0 直接从 V3/V2 `data` 顶层读取（兼容 `data.vipinfo`），UI 皇冠角标叠 `svip_level` 数字显示 `SVIP N`；`lite` 下公开文档为概念版成长等级/积分。消费方必须结合 `membership_summary.identity` 使用 |
| `data.vipinfo` | 部分接口（如资料类接口）的会员子对象 | 官方 `gr3/m0.g0`/`LoginHistoryUserManager` 从 `data.vipinfo` 读 `vip_type`/`user_type`/`svip_level`/`svip_score`；内核 summary 同时兼容顶层与 `vipinfo` |
| `data.vip_level` | 上游**没有**这个字段 | 不要用 `vip_level ?? vip_type` 回退取值（那会把类型码当等级），内核也不伪造该字段 |
| `data.busi_vip[]` | 概念版业务线（`product_type` 为 `svip`/`tvip`） | 只在概念版语境代表概念版会员；standard 下规范化摘要完全不用它判断主站 SVIP/会员状态 |

### `data.membership_summary` 结构

```json
{
  "identity": "standard",
  "is_member": true,
  "member_type": "suvip",
  "level": 3,
  "growth_score": 1234,
  "level_source": "svip_level"
}
```

- `identity`：`"standard"` 或 `"lite"`，严格等于本次请求的 `ctx.identity`（服务端解析 `identity` query/请求头/cookie 注入），同 userid 切换身份不会串。
- `is_member` / `member_type`：`member_type` 取值 `none` / `vip` / `suvip`。standard 规则：`user_type & 16 != 0` 或 `vip_type=6` → `suvip`；否则 `vip_type in 1..=4`、`m_type in 1..=4`、`is_vip=1` 或 `user_type & 8 != 0` → `vip`；其余（含被官方排除的 `vip_type=5`）→ `none`。lite 下额外保留概念版 `busi_vip` 中生效的 `svip`/`tvip` 归为 `vip`（概念版会员不等于 `suvip`）。
- `level`：仅当 `is_member=true` 且读到正整数 `svip_level` 时输出；非会员、缺失或为 `0` 时为 `null`（宿主据此显示“暂无数据/未开通”，**不会出现 `SVIP 0` / `VIP 0`**）。口径：standard 为主站 SVIP 角标等级，lite 为概念版成长等级。
- `growth_score`：正整数成长值；缺失或为 `0` 时为 `null`。
- `level_source`：`level` 的来源路径。顶层命中为 `"svip_level"`，嵌套命中为 `"vipinfo.svip_level"`；来自后备接口时为 `"user_detail.svip_level"`、`"user_info.svip_level"`（或对应 `.vipinfo.svip_level`）；`level` 为 `null` 时为 `null`。
- 该块只含语义数据，不输出“VIP N / SVIP N”等展示文案，文案由宿主生成；也不包含 `token`/`vip_token` 等凭证。

### standard / lite 主查询与后备数据源（依 Player 22.0.0 静态逆向核对）

- **lite**：保持原行为，`GET https://kugouvip.kugou.com/v1/get_union_vip` 且 `busi_type` 固定 `"concept"`，不触发后备请求，仅在响应上追加 `membership_summary`。
- **standard**：Player 22.0.0 全包 smali 与默认配置均无 `/v1/get_union_vip` 或 `busi_type=concept`。内核按官方默认链路改为：
  1. 主查 **V3**：`GET https://gateway.kugou.com/vipos/v1/vip_info/detail/query`，Header `KG-TID: 524`，query 为 `W()` 基础参数 + `kugouid`、`clientappid=1005`、`clienttoken`、`clientver`、`infotype=1`、`level_flag=1`、`tone_flag=1`、`tone_packet=1`、`nameplate_flag=1`、`fancy_flag=1` 及 Android 签名（无 `busi_type=concept`）。官方开关 `listen.switchparam.vip_config` 默认未禁用 V3。
  2. **V2 主链路回退**：若 V3 网络失败、HTTP 非 200、业务 `status != 1` 或 `data` 非 JSON 对象，请求 **V2**：`GET https://gateway.kugou.com/vip/user/vipinfoV2`（参数与 `KG-TID` 同 V3）。V2 可用则以 V2 响应作为主响应；V2 也不可用时保留 V3 原始响应（若 V3 无可用 `data` 对象则原样返回，不伪造 data）。
  3. **等级后备**：主响应业务成功但 `data`（含 `vipinfo`）的 `svip_level` 或 `svip_score` 缺失/为 0 时，依次请求 `/v3/get_my_info`（同 `/user/detail`，标签 `user_detail`）与 `/user/info`（标签 `user_info`，仅当 `svip_level` 仍缺失时请求 `user_info`）。
  
  后备结果**只用于补齐 `membership_summary`**，不改写主响应原始字段；后备请求失败不影响主响应返回。
- **路由 `GET/POST /user/info` 按身份分流**：
  - `standard`：`POST https://relationuser.kugou.com/v2/get_my_userinfo`（配置键 `listen.relation.url.get_my_userinfo_v2`，官方 `GetUserInfoProtocol`）。query 为 `plat=1`、`clienttime`（**秒**）及基础参数 + 含 body 的 Android 签名；body（`application/json`）仅 `{"userid": <long>, "p": rsa_pk_upper({"clienttime": 同一秒级ct, "token": token}), "source": 0}`（RSA raw NOPADDING 右补零大写 hex，与官方 `gr3/k0` 一致）。
  - `lite`：保持上游 PR #252 `user_info.js` 原行为：`POST http://relation.user.kugou.com/v1/get_my_userinfo`（RSA `p` 内毫秒 `clienttime`、`key=signParamsKey`）。
  - 注意：该接口返回含手机号/第三方信息等敏感资料，调用方需妥善保护。

官方 Player V22 与 TV v2.1.2 的完整工作链路、签名/RSA 公式、`/v5/url` 免费/付费取流差异与 smali 证据见研究报告 [`docs/research/kugou-apk-v22-tv-chain-analysis.md`](docs/research/kugou-apk-v22-tv-chain-analysis.md)。HiFi 以上与蝰蛇音质/音效端侧播放链（母带 VNS、蝰蛇HiFi DRL、超清 SR 模型、全景声3.0 多流渲染）见 [`docs/research/player-v22-hifi-viper-quality-playback.md`](docs/research/player-v22-hifi-viper-quality-playback.md)。

### 真实账号口径核对（实网探针）

当前仓库内 `tests/fixtures/user_vip_detail_*.json` 为公开 Issue #179 结构/契约设定的**脱敏样例**，`tests/fixtures/vip_info_detail_v3_standard_sample.json` 为按 Player 22.0.0 `m$b`/`m$c` 逆向字段结构编写的**合成脱敏样例**，均非真实 SVIP3 实网抓取（沙箱无真实 token）。拿到真实凭证后运行以下 `#[ignore]` 探针（自动脱敏 `userid`/`clienttoken`，不打印 token），即可核对两套身份的原始 `vip_type/user_type/svip_level/svip_score` 与 summary：

```bash
KG_LIVE=1 KG_TOKEN=<token> KG_USERID=<uid> KG_DFID=<dfid> KG_MID=<mid> \
  cargo test --test smoke user_vip_detail_dual_live_probe -- --ignored --nocapture
```

> **宿主（md3Music）同步提醒**：仅改内核不会让界面自动变成 `SVIP 3`。宿主 `kugou_models.dart` 需删除 `vip_level ?? vip_type` 取值、改读 `membership_summary`（同时保留 `vipType/svipLevel/svipScore` 原始值）；`saver_account_stats.dart` 的等级文案用 `membership_summary.level` 生成 `SVIP $level`、为 `null` 时显示“暂无数据”，并同步更新 `saver_account_stats_test.dart` 中 `vipLevel: 6 → 'VIP 6'` 的旧断言。

## HiFi 以上与蝰蛇音质支持（Player V22 逆向对齐）

基于标准版 Player 22.0.0 APK 静态逆向（`entity/k` 枚举、`KGMusic.getNearestSongQualityHash`、`UrlRequestor`、`QualityFeeUtils`、`KGPlayerManager.S3`）落地的业务扩展，**不改变既有默认取流行为与 `membership_summary` 6 字段契约**：

### 音质档位与 `type_id`

- `quality::SPECS` 新增 **`viper_hifi`**（type_id=53，`quality="viper_hifi"`，label `蝰蛇HiFi`）与 **`viper_atmos3`**（type_id=99，`quality="viper_atmos3"`，label `蝰蛇全景声3.0`）；`QualitySpec` 全档位新增 `type_id` 字段（官方 `entity/k.getType()` 数值：`flac=3, high=4, super=5, viper_atmos=9, viper_tape=30, viper_clear=33, viper_hifi=53, viper_atmos3=99, 320=2, 128=1, multitrack=-2`）。
- `320` 的 label 对齐官方 `高品音质`；`super` label 写为 `Hi-Res(super)`（官方枚举中 `super` 与 `high` 中文 label 同为 `Hi-Res音质`，保留可区分文案，机器判断请用 `code`/`type_id`）。
- **`QUALITIES`（9 档）保持不变**：它是 `/song/url/new`（`/v6/priv_url`）上传 `qualities` 并按下标对齐响应 `url` 数组的契约数组；Player 官方对 `viper_hifi`/`viper_atmos3` 走 `/v5/url` 单档取流，不混入该数组。
- `normalize_code` 新增 `viper_hifi`（及别名 `viperhifi`/`viper-hifi`）、`viper_atmos3`（及 `viperatmos3`/`atmos3`）、`viper_clear2`（家族归一 `viper_clear`）。`quality_info` 新增 `type_id` 与 `requires_client_dsp` 布尔字段；请求 `viper_clear2` 时 `quality_info.requested` 精确保留 `"viper_clear2"` 原字符串。

### `/song/url`（`/v5/url`）参数扩展

`quality` 字符串原样透传（`viper_hifi`、`viper_atmos3`、`viper_clear2` 均可直接传），另提供两个 **opt-in** 参数（默认均不发送）：

| query 参数 | 作用 |
|---|---|
| `usable_quality` / `usable_quality_auto=1` | 显式传数值 `usable_quality` 时优先使用；或传 `usable_quality_auto=1` 按请求 `quality` 自动映射官方数值 `type_id`（如 `viper_hifi→53`、`viper_atmos3→99`、`viper_clear2→33`）。与官方 `UrlRequestor` 的 `QualityFeeUtils.q(type, true)` 对应 |
| `quality_demotion=1` | 传 `quality_demotion="1"`（字符串，与官方一致）。仅接受 `1`/`true`/`"1"`/`"true"`，`"0"` 不开启 |

代码层抽出 `song_url::build_song_url_options(q, ctx)` 与 `song_url::apply_song_url_response(&mut res, quality)`，便于下游编程式复用与本地 HTTP 验参。

### 官方回退图与双命名哈希提取

- `quality::official_fallback_chain(requested)`：复现 `KGMusic.getNearestSongQualityHash` 特殊档回退关系——`viper_atmos3 → viper_atmos → super → high...`；母带与超清互备后落到 `viper_hifi`（官方 `53` 之后源码先跳索尼 360RA L3 外部档位再汇入常规阶梯，内核未定义 360RA code，折叠到 `super` 起的常规阶梯并已在文档注明）。原有保守 `fallback_chain`（特殊档不互落）保持默认不变。
- `quality::extract_quality_hash(song, code)` / `quality_hash_keys(code)` / `official_quality_candidates(song, requested)`：兼容蛇形（`hash_viper_tape`、`hash_viper_atmos`、`hash_viper_clear`）与驼峰/Map 键（`hashViperHiFi`、`hashViperAtmos3`、`hashViperMastertape`、`viper_atmos3`），**严格区分 `flac`（`hash_flac`/`sqHash`）与 `super`（`hash_super`/`hashSuper`）**，绝不拿普通 `hash` 冒充特殊档哈希。

### 音质权益提示（`/user/vip/detail` 的 `data.quality_rights` 与 `/privilege/lite`）

- **`identity=standard` 的 `/user/vip/detail`** 在 `data` 平级新增 `quality_rights` 对象（`membership_summary` 仍严格 6 字段；`lite` 不注入该字段）：从主响应、`vipinfo` 嵌套与后备数据源合并读取 `user_type`、`vip_type`、`m_type` 和 `vip_assets_expand_info.user_right_type`（兼容对象或 JSON 字符串），按官方 `QualityFeeUtils.B/D` 输出：
  - tier 3 主门槛 `user_type & 16 != 0`（`svip_user_type_bit16`）——注意与 `membership_summary` 的 `suvip`（允许 `vip_type=6` 或）口径不同，官方蝰蛇 tier 3 认的是 `user_type` 第 16 位；
  - `vip_type == 6` 时的资产位掩码兜底：`bit0(1)` 母带、`bit1(2)` 超清、`bit2(4)` 全景声（`viper_atmos3` 映射 `viper_atmos` 共用 bit2），**`viper_hifi` 不支持资产位掩码兜底**（`asset_fallback_eligible=false`）；
  - 每档给出 `gate` 与 `account_eligible_hint`（仅账号侧提示：客户端 `q1.C2()`/`dl5/h.e` 灰度开关、歌曲 `qualityMap` 位与上游服务端最终鉴权不在内，不做权益绕过）。
- **`/privilege/lite`** 上游请求 `qualities` 列表补充 `viper_hifi`、`viper_atmos3`，`quality_capabilities.songs[].options` 现在能识别这两档（及 `viper_clear2` 别名），每项附加 `type_id`、`default_listen_gate`、`requires_client_dsp`；两者仍 `downloadable=false`，只在能力诊断中如实报告，不自动开放手动下载。

> **端侧边界提醒**：官方母带 192k/96k VNS 原生链、蝰蛇HiFi DRL 效果器、超清 96kHz SR 神经网络超分（SRNet `.dla` 模型）、全景声3.0 `libpanoramic3p0.so` 多流渲染都在 App 原生播放器 `.so` 内完成。宿主若用普通解码器播放拿到的链接，只得到原始码流解码，不会自动具备上述端侧处理；`quality_info.requires_client_dsp=true` 即用于标识这类档位。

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
