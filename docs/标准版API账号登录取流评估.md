# 标准版 API 账号登录与取流可行性评估

- 评估日期：2026-12-24
- 评估对象：`kugou-api-core`（当前 `main`，提交 `7ef4cf5`）
- 对照参考：`MakcRe/KuGouMusicApi@main` 的 `util/config.json`、`util/request.js`、`util/helper.js`、`util/crypto.js` 及 `module/login*.js`、`module/song_url*.js`
- 评估方式：静态代码与上游协议对照 + 匿名只读实网探针。**未本地构建，未用真实账号登录，未提交或推送任何代码。**

> 先给结论：**标准版登录与取流在协议上可行，标准版登录入口当前也确实存活；但它不是改两个 URL 就能完成的开关，而是一整套与概念版（lite）并行的身份体系。**
>
> 1. 标准版与 lite 的差异覆盖 appid、clientver、签名盐、signKey 盐、RSA 公钥、登录密文参数、取流参数与 key 派生，任何一项不匹配都会被上游以 `20006`（签名错误）或 `20017/20018`（登录态与 appid 不匹配）拒绝。
> 2. 仓库已有部分标准版零件，但**登录与取流两条主链路全部硬编码为 lite**，且现有会话凭证存储不记录签发身份。单独切登录或单独切取流都会造成 token 身份错配，进而破坏其余 60+ 个业务端点。
> 3. 切换 appid **不会增加账号权益**。标准版能否带来更高音质/更全能力，取决于同一账号在标准版产品下的真实权益，必须用真实账号 A/B 验证；本次没有做、也不应通过绕过会员校验的方式去做。
> 4. **建议暂不整体迁移。** 若目标明确（如标准版专属能力或稳定性），先做一个隔离的“标准版身份 Profile”验证支线，通过真实账号验收后再决定是否双身份长期并存。

---

## 1. 身份体系速览

| 维度 | 概念版 / lite（本仓库默认） | 标准版 / standard（上游参考默认） |
| --- | --- | --- |
| appid | `3116` | `1005` |
| clientver（请求层默认） | `11440` | `20489`（上游 `util/config.json`；本仓库部分模块用 `20789`） |
| Android 签名盐 | `LnT6xpN3khm36zse0QzvmgTZ3waWdRSA` | `OIlwieks28dk2k092lksi2UIkp` |
| `signKey` 盐（取流 key） | `185672dd44712f60bb1736df5a377e82` | `57ae12eb6890223e355ccfcb74edf70d` |
| `signParamsKey` 盐 | `LnT6xpN3khm36zse0QzvmgTZ3waWdRSA` | `OIlwieks28dk2k092lksi2UIkp` |
| RSA 公钥（登录 `pk`、云歌单 `p`） | `PUBLIC_LITE_RAS_KEY` | `PUBLIC_RAS_KEY` |
| Web 签名盐（登录 H5 流程） | `NVPh5oo715z5DIWAeQlhMDsWXXQV4hwt`（两版共用） | 同左 |

本仓库的默认身份见 `src/config.rs:4-15`、`src/helper.rs:4-10`；上游参考的默认身份见其 `util/config.json`（`appid: 1005`、`clientver: 20489`，`liteAppid: 3116`、`liteClientver: 11440`）。也就是说：**上游参考实现默认就是标准版，本仓库是主动选择 lite 的分支**，所以标准版协议在上游有较完整的对照实现可抄。

---

## 2. 登录链路差异（登录不只是换 appid）

| 登录方式 | 本地 `src/modules/login.rs` 现状 | 标准版上游参考 | 迁移要点 |
| --- | --- | --- | --- |
| 二维码取 key `/login/qr/key` | `appid=1001/1014`，`qrcode_txt` 固定 `appid=3116`，`srcappid=2919`，web 盐（`login.rs:473-486`） | `qrcode_txt` 的 appid 用平台值 `1005`，其余同构（`login_qr_key.js`） | 只需把 `qrcode_txt` 中的 appid 按身份切换；注意请求层默认参数也会带 lite appid/clientver |
| 二维码状态检查 `/login/qr/check` | `appid=3116`、`srcappid=2919`、带 `dev`、web 盐（`login.rs:390-403`） | `appid=1005`、`srcappid=2919`、带 `dev`、web 盐（`login_qr_check.js`） | appid 切 1005，并用标准版默认参数签名；`dev` 必须继续带，否则后续 token 续期易 20018 |
| 手机验证码 `/login/cellphone` | 恒用 lite `t1/t2` 密钥与 `dev/gitversion`（`login.rs:168-175, 191-197`） | 标准版 `t1=0`、`t2=0`、`t3="MCwwLDAsMCwwLDAsMCwwLDA="`，不发 `dfid/dev/gitversion`；`pk` 用标准 RSA 公钥，`key` 用标准 `signParamsKey`（`login_cellphone.js`） | 不是换常量，需要按身份分支重构请求体；`crypto_rsa_encrypt` 默认用 lite 公钥（`crypto.rs:359-363`），必须显式传标准公钥 |
| 密码登录 `/login` | 固定 lite 请求体 + `rsa_pk` 默认 lite 公钥（`login.rs:89-135, 42-45`） | 请求体结构两版一致（`t1/t2/t3` 固定值），差异在平台相关的 RSA `pk` 与请求层 appid/clientver/签名盐（`login.js`） | 需给 `rsa_pk` 注入身份公钥，并让请求层走标准身份 |
| Token 续期 `/login/token` | 恒用 lite AES key `c24f74ca...`/iv `adc01946...`、lite `t1/t2`、带 `dev/gitversion`（`login.rs:508-531, 555-558`） | 标准版 AES key `90b8382a1bb4ccdcf063102053fd75b8`/iv `f063102053fd75b8`；`t1=0`、`t2=0`、`t3=...`、不带 `dev`（`login_token.js`） | 续期与登录必须成对切换，否则登录拿到的 token 第一次续期就失效/20018 |

另外，设备注册 `/register/dev`（`src/modules/register_dev.rs:70-81`）也默认走 lite `rsa_encrypt2` 与 lite 签名；上游标准版按平台选择标准公钥。若标准版会话要复用本机 `device_info.json`，需确认设备注册身份与登录身份一致，否则 `dfid/mid` 可能被风控判异常（本次未实测）。

---

## 3. 取流链路差异

本地有两条取流路径：

- `/song/url` → `src/modules/song_url.rs` → `GET https://gateway.kugou.com/v5/url`，`x-router: trackercdn.kugou.com`，按单档 `quality` 请求，`encryptKey=true` 计算 `key`。
- `/song/url/new` → `src/modules/song_url_new.rs` → `POST http://tracker.kugou.com/v6/priv_url`，请求体带 9 档 `qualities` 与 `vip_token`，是 VIP 高音质的优先路径。

| 维度 | 本地 lite 现状 | 标准版上游参考 | 影响 |
| --- | --- | --- | --- |
| `/v5/url` `pid` | `411`（`song_url.rs:132`） | `2` | 标准版必须改，否则参数形态不匹配 |
| `/v5/url` `page_id` | `967177915`（`song_url.rs:128`） | `151369488` | 同上 |
| `/v5/url` `ppage_id` | 已刻意删除默认注入，仅调用方显式传入才透传（`song_url.rs:12-14, 140-144`） | 默认 `463467626,350369493,788954147`（lite 为 `356753938,823673182,967485191`） | **注意：不要为了对齐标准版把默认 `ppage_id` 盲目加回来**；仓库注释说明它曾被用来尝试解锁无版权歌曲，属于权益旁路，需单独评估合规性 |
| `/v5/url` `key` | `helper::sign_key` 硬编码 lite 盐 `185672dd...`，appid 默认 3116（`helper.rs:106-110`） | 标准盐 `57ae12eb...` + `appid=1005` + mid + userid（`helper.js::signKey`） | 不改 key 派生，标准版请求会被判 `20006`/无效 |
| `/v5/url` 默认身份 | 请求层注入 appid `3116`、clientver `11440`，签名用 lite 盐（`request.rs:583-605, 646-651`） | appid `1005`、clientver `20489`，签名用标准盐 | 需要请求层身份切换；注意 `clientver` 在 `song_url.rs` 的 params 中被覆盖为 `11430`，两版相同 |
| `/v6/priv_url` 网关/路由 | 直连 `http://tracker.kugou.com`，无 `x-router`（`song_url_new.rs:107-112`） | `http://gateway.kugou.com` + `x-router: tracker.kugou.com`（`song_url_new.js`） | 本地写法是否兼容标准版未验证；迁移时应按上游形态或实测确认 |
| `/v6/priv_url` tracker key | `md5(hash + 185672dd... + APP_ID(3116) + mid + userid)`（`song_url_new.rs:85-88`） | `md5(hash + 185672dd... + appid(平台值，标准版为 1005) + mid + userid)` | 盐本身两版相同，但 **appid 必须随身份变为 1005**；本地引用了 `config::APP_ID`（3116），会算错 |
| `/v6/priv_url` `pid` | 请求体 `tracker_param.pid = "411"`（`song_url_new.rs:93`） | 标准版上游仍为 `"411"` | 这一项两版一致，不要误改 |
| 身份来源 | 请求层无标准身份入口，模块也未设置 `standard_signature` | 请求层默认身份即标准版 | `/v6/priv_url` 在本地完全没有标准版开关，需要显式加 |

---

## 4. 当前仓库对标准版的已有支持与缺口

### 已有零件（可复用）

- `helper::signature_android_params_standard`：标准 Android 签名（`src/helper.rs:45-61`）。
- `helper::sign_params_key_standard`：标准 `signParamsKey`（`src/helper.rs:122-126`）。
- `RequestOptions::standard_signature`：请求层可切 appid=1005、clientver=20789 并使用标准盐（`src/request.rs:142-143, 244-247, 587-605, 646-651`）。
- `crypto::PUBLIC_RAS_KEY`：标准版 RSA 公钥已内置（`src/crypto.rs:304`）。
- 已有模块在实网验证过标准版：动态封面 `dycover.rs`（1005/20489）、刷刷 `extras.rs`（1005/20489 + 标准盐）、长音频 `longaudio.rs`（1005/20789）、综合搜索 `search_mixed.rs`（1005/20789）、云歌单写接口 `playlist.rs`（1005/20489/标准公钥）。`tests/smoke.rs:933-961` 有标准盐黄金向量，`tests/smoke.rs:2043` 有云歌单标准 key 黄金值。

### 关键缺口（都是主链路）

1. **默认身份写死 lite**：`src/config.rs:4-15` 的 `APP_ID=3116`、`CLIENT_VER=11440` 被大量模块直接引用；`request.rs` 默认注入 3116/11440/lite 盐。
2. **`sign_key` / `sign_params_key` 只认 lite 盐**：`helper.rs:106-120`。取流 `/v5/url` 的 `encryptKey` 直接受影响；标准版 `signKey` 盐未封装。
3. **RSA 默认 lite 公钥**：`crypto.rs:359-368`，`crypto_rsa_encrypt`、`rsa_encrypt2` 默认 `PUBLIC_LITE_RAS_KEY`，密码/验证码/续期/设备注册都受影响。
4. **登录四个流程全部硬编码 lite**：见第 2 节。
5. **`song_url.rs` 全部参数与 key 按 lite 写死**；`song_url_new.rs` 的 tracker key 使用 `config::APP_ID`。
6. **clientver 标准值不统一**：上游 `config.json` 是 `20489`，本仓库 `request.rs:596` 的 `standard_signature` 注入 `20789`，而 `dycover.rs:31-32`、`playlist.rs:29-31`、`extras.rs:90-108` 用 `20489`，`search_mixed.rs`/`longaudio.rs` 用 `20789`。不同端点可能确有不同版本要求，但**没有一个统一的标准版 Profile**，整体迁移时这是隐性坑。
7. **宿主层凭证不带身份标签**：`md3Music/lib/services/kugou_api/kugou_api_client.dart` 只把 `token/userid/vip_token/t1` 等放进 cookie/Authorization（约 233-240、4265-4309 行）。即便本仓库新增标准版登录，只要宿主仍把该 token 当 lite token 发给其他接口，就会 20018。**这是跨仓库改动，不能只改 kugou-api-core。**
8. **测试缺口**：现有测试只对标准版辅助端点做了签名黄金值；没有标准版登录请求体、标准版 `song_url` 参数/key、标准版 token 续期的回归测试。

---

## 5. 身份绑定是硬约束（仓库内已有事故记录）

仓库多处注释记录了同一结论：**上游按 token 的签发身份校验请求 appid，lite token 配标准版 1005 请求恒被拒。**

- `src/modules/blacklist.rs:9-13`：本 App 的登录 token 全部由概念版身份签发，换标准版 1005 一律 `error_code=20018`（登录已过期）；参考实现是标准版服务端，其标准公钥/盐不可照搬。
- `src/modules/user_preference.rs:15-17`：同上，身份必须留在概念版。
- `src/modules/user.rs:1474-1477`：已购单曲接口换标准版 1005 回 `20018`。
- `src/modules/playlist.rs:212-213, 329-333, 689-690`：云歌单 v1 旧协议发标准版 1005 profile，对 3116 签发的 token 恒 `20017`；改为概念版 profile 后才通过。
- `tests/smoke.rs:1761-1775`：实网探针注释再次确认 3116 token + 1005 profile 恒 20017。

推论（本次未做真实账号双向实测，但机制对称、风险很高）：

- **只切登录为标准版**：新 token 拿到后，现有 lite 取流和其余 60+ 个 lite 业务端点大概率全部 20017/20018，等于全 App 登录态失效。
- **只切取流为标准版**：现有 lite 登录拿到的 token 会被标准版取流端点拒绝（20017/20018），取流直接不可用。
- **登录 + 取流都切标准版，其他不动**：用户信息、歌单、权益查询、听歌上报、评论、云盘等仍会失败。要可用，就必须把整条会话涉及的端点全部切到标准版，或维护两套独立身份会话。

因此这不是“取流路径的局部优化”，而是**会话身份体系迁移**。

---

## 6. 匿名实网探针（2026-12-24，本机直连）

为避免只做纸面推断，用 Python 标准库对公开登录/取流入口做了少量只读匿名请求（未使用任何账号凭证，未登录成功，未获取会员资源；每个入口最多几次请求）。

| 探针 | 请求身份/签名 | 结果 | 解读 |
| --- | --- | --- | --- |
| 二维码取 key `GET https://login-user.kugou.com/v2/qrcode` | 标准版参数（`appid=1001`、`qrcode_txt` 内 appid=1005、`clientver=20489`、web 盐签名） | HTTP 200，返回 `data.qrcode` 与二维码 PNG | 标准版二维码登录入口当前存活、签名被接受 |
| 同上 | lite 参数（`qrcode_txt` 内 appid=3116、`clientver=11440`、web 盐签名） | HTTP 200，返回 `data.qrcode` | 现有 lite 登录入口同样存活 |
| 二维码检查 `GET https://login-user.kugou.com/v2/get_userinfo_qrcode` | 标准版 / lite 各一次，qrcode 为无效占位串 | 两者均 HTTP 200：`{"data":{"status":0},"status":1,"error_code":0}` | 两版检查接口均正常受理；未扫码故 status=0，符合预期 |
| `/v5/url`（周杰伦-晴天 hash，匿名） | appid=1005 + 标准盐签名 + 标准版 pid/page_id/ppage_id | HTTP 200，`status:2, errcode:20028` | 签名层通过，进入业务/风控层 |
| 同上 | appid=3116 + lite 盐签名 + lite 参数 | HTTP 200，`status:0, errcode:20028` | 现有 lite 形态同样进入风控层 |
| 交叉错盐 | 1005 + lite 盐；3116 + 标准盐 | 两者均 `errcode:20006, errmsg:"err signature"` | **实证：appid 与签名盐必须成对匹配**，标准版不是换个 appid 就行 |
| `/v6/priv_url`（匿名） | 按上游参考构造的标准/lite 签名请求 | 探针构造均得 `error_code:20006` | 本次未把该探针调通，结论为“未验证/不确定”，不作为标准版不支持 v6 的证据 |

对结果的如实说明：

- `20028` 在本仓库 `src/modules/verify.rs:1-3` 的注释中是“需二次安全验证”，不是成功；匿名请求使用随机 `dfid/mid` 触发风控是预期现象，**不能据此判断标准版或 lite 取流是否可用，更不能据此判断音质/权益**。
- 本次探针**没有拿到任何真实播放 URL**，也没有验证标准版 token 签发、续期、vip_token、音质档位。
- 结论边界：探针只证明了“标准版登录入口存活”和“标准版取流签名协议被上游识别”；端到端可用性必须用真实账号在后续验证阶段完成。

---

## 7. 收益、成本与风险评估

| 维度 | 评估 | 说明 |
| --- | --- | --- |
| 协议可行性 | 中高 | 上游参考默认标准版，协议差异全部有对照实现；登录入口实测存活 |
| 取流/音质收益 | **不确定，偏中性** | 换 appid 不改变账号会员等级；普通账号不会因 1005 就拿到无损/母带。标准版可能在与标准版产品权益匹配、接口完整度、稳定性上有差异，但必须同账号 A/B 实测才能下结论 |
| 登录稳定性收益 | 不确定 | 标准版是上游默认、更新更及时；但 1005 是主流客户端身份，匿名探针也看到 20028 风控，未必比 lite 更宽松 |
| 工程成本（整体迁移） | 高 | 登录 4 条流程 + 取流 2 条 + 请求层默认身份 + `sign_key`/RSA/设备注册 + 所有硬编码 3116/11440 的模块审计 + 宿主凭证存储改造 + 全量回归 |
| 工程成本（双身份 Profile 支线） | 中 | 可隔离在新增路由/开关内，复用现有标准盐/标准公钥零件，但需要宿主配合保存身份标签 |
| 账号/合规风险 | 高 | 非官方接口，身份切换可能触发 20017/20018/20028、设备异常、风控甚至账号受限；不得绕过会员校验；token/vip_token 属敏感凭证，不得入库、入日志、提交 |
| 维护风险 | 中高 | 上游默认标准版，本仓库 lite 分支已积累大量“身份必须留概念版”的教训；双身份并存会让每个新模块都要声明身份 |

---

## 8. 方案对比与建议

### 方案 A：整体迁移到标准版（不推荐直接做）

- 做法：把默认身份改成 1005/20489，登录、取流、全部模块、宿主凭证一并切。
- 优点：单一身份，长期与上游默认对齐，新端点照抄成本低。
- 缺点：爆炸半径覆盖整个 App；现有所有基于 lite 的实网经验/回归测试需要重做；宿主 Dart 层需同步；一旦标准版对某些端点有更高风控（20028）或产品权限差异，整体不可用，回退成本高。
- 估算：≥15 人日 + 多轮真机回归（粗略量级，非承诺）。

### 方案 B：隔离的标准版身份 Profile（若确认要推进，推荐）

- 做法：引入显式 `IdentityProfile`（appid、clientver、android 盐、signKey 盐、signParamsKey 盐、RSA 公钥、默认 UA/设备头策略），`RequestOptions` 携带 profile；`login` 与 `song_url*` 按 profile 分支；宿主凭证增加 `identity=standard|lite` 标签并只在匹配的端点发送；默认仍走 lite，标准版作为新路由或特性开关灰度。
- 优点：可小步验证、随时回退；不影响现有 lite 主链路；验证结果可量化后再决定是否扩大。
- 缺点：需要跨 `kugou-api-core` 与 `md3Music` 两仓库改动；双身份会话/切换的产品逻辑需要设计。
- 建议先做时间盒 Spike（约 2–4 人日）：只实现标准版登录（QR 优先）+ 标准版 `/v5/url` + `/v6/priv_url` 探测接口，不接正式 UI。

### 方案 C：只切登录或只切取流（不可行）

见第 5 节：token 与 appid 强绑定，部分切换必然导致 20017/20018。

### 方案 D：保持 lite 默认，仅继续补齐标准版辅助端点（现状，推荐）

- 现状已经用标准版身份调用少数“只认 1005”的辅助接口（动态封面、刷刷、长音频、综合搜索、云歌单写接口），主链路保持 lite。
- 如果本次目标只是“评估”，建议维持现状，把资源投到已验证收益更高的方向（如音质档位识别、播放稳定性），而不是身份迁移。

**综合建议：结论为“有条件可行、当前不建议整体迁移”。** 先明确业务目标（是要更高音质、登录稳定性，还是标准版专属功能？），再决定是否启动方案 B 的 Spike。

---

## 9. 若决定推进：验证清单与验收标准

> 以下为后续实施阶段的工作项，本次均未执行（未本地构建、未真实账号登录）。

### 9.1 离线单测（先做，不联网）

1. 标准版 `signKey` 黄金向量（含 1005/20489/标准盐/mid/userid），覆盖 `/v5/url` `key` 计算。
2. 标准版 `signParamsKey` 黄金向量（登录验证码 `key`）。
3. 标准版登录请求体断言：
   - QR key：`qrcode_txt` 含 `appid=1005`；QR check：`appid=1005` 且保留 `dev`。
   - 手机验证码：`t1=0`、`t2=0`、`t3=MCwwLDAsMCwwLDAsMCwwLDA=`，无 `dfid/dev/gitversion`，`pk` 用标准公钥。
   - Token 续期：`p3` 用标准 AES key/iv，`t1=0`、`t2=0`、无 `dev`。
   - 密码登录：`pk` 用标准公钥，请求层 appid=1005/clientver=20489/标准盐。
4. `/v5/url` 标准版参数断言：`pid=2`、`page_id=151369488`；`ppage_id` 仅显式传入才出现。
5. `/v6/priv_url` 标准版断言：`tracker_param.key` 使用 appid=1005，`pid` 保持 `"411"`。
6. 用本地 mock 上游验证请求层在 `standard` profile 下注入的 appid/clientver/signature 与预期逐字节一致。

### 9.2 真实账号 A/B（需用户提供测试账号与授权，勿用主账号）

对同一账号、同一批歌曲（免费曲、普通 VIP 曲、无版权/付费曲各若干），分别走 lite 与标准版：

1. **登录**：标准版扫码登录能否拿到 `token/userid/vip_token/vip_type/t1`；手机验证码/密码登录是否可用。
2. **续期**：标准版 `/login/token` 连续续期 2–3 次，24–72 小时观察是否 20018；续期后取流是否仍有效。
3. **取流**：`/v5/url`（128/320/flac/high）与 `/v6/priv_url` 的 HTTP 状态、`errcode/error_code`、`fail_process/priv_status`、返回 URL 是否非空、实际文件头/码率/位深/采样率；对比两版是否一致。
4. **权益对照**：以 `/privilege/lite` 或标准版对应权益接口的 `exists/obtainable/require_vip_type` 为准，确认标准版没有“凭空多出权益”；不绕过任何会员校验。
5. **交叉验证**：标准版 token 调 lite 端点、lite token 调标准版端点，确认是否 20017/20018（预期会失败，用于证实必须整套迁移）。
6. **全链路回归**：若扩大范围，逐一验证用户信息、歌单读写、搜索、听歌上报、评论、云盘、设备管理、签到等端点。
7. **风控观察**：20028/SSA 频次、设备列表是否异常新增、是否触发踢下线。

### 9.3 停止/继续判定

- 标准版 token 被现有业务端点拒绝，且无预算做整套迁移 → **停止**。
- 标准版在同账号下没有更高可用音质或稳定性收益 → **停止**。
- 标准版在目标场景有明确、可复现的收益且风控可接受 → 再评估双身份长期方案与宿主改造。

---

## 10. 需要业务侧确认的问题

1. 本次要解决的**真实目标**是什么：更高音质？登录/续期稳定性？标准版专属接口？还是与上游参考对齐？
2. 是否有可用的测试账号（会员等级、是否接受短期设备新增记录）？
3. 是否接受**双身份/双会话**的产品形态，还是只接受单一身份整体切换？
4. 是否愿意同步修改 `md3Music` 宿主的凭证存储（加身份标签）与登录 UI？
5. 是否有明确的合规边界要求（例如不得使用非官方 appid 身份、不得绕过任何会员权益）？

---

## 附录：参考来源

- 本仓库：
  - `src/config.rs`、`src/helper.rs`、`src/request.rs`、`src/crypto.rs`
  - `src/modules/login.rs`、`song_url.rs`、`song_url_new.rs`、`register_dev.rs`
  - `src/modules/blacklist.rs`、`user_preference.rs`、`user.rs`、`playlist.rs`、`dycover.rs`、`extras.rs`、`longaudio.rs`、`search_mixed.rs`
  - `tests/smoke.rs`、`tests/quality_kernel.rs`
  - `README.md`
- 上游参考（`MakcRe/KuGouMusicApi@main`）：
  - `util/config.json`、`util/request.js`、`util/helper.js`、`util/crypto.js`、`util/index.js`
  - `module/login.js`、`login_qr_key.js`、`login_qr_check.js`、`login_cellphone.js`、`login_token.js`
  - `module/song_url.js`、`song_url_new.js`
- 宿主侧参考：`md3Music/lib/services/kugou_api/kugou_api_client.dart`、`docs/audio-quality-assessment.md`
- 实网探针：2026-12-24 本机 Python 标准库匿名请求 `login-user.kugou.com`、`gateway.kugou.com`（结果见第 6 节；未保存任何凭证或响应全文）
