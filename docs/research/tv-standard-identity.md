# 标准版 Android / TV 身份调研笔记

- 调研日期：2026-12-25（Asia/Shanghai）
- 任务：只读调研，不修改任何 Rust 源码；仅写本文件。
- 方法：读取公开 GitHub 仓库源码（[MakcRe/KuGouMusicApi](https://github.com/MakcRe/KuGouMusicApi)、[daititii/KugouHook](https://github.com/daititii/KugouHook)、[2539421072/WhaleBeat](https://github.com/2539421072/WhaleBeat)）与 crates.io 上 `kugou_sdk 0.2.5` 的源码/文档；**未抓包真机、未发实网请求、未用任何账号**。
- 可信度约定：**事实**＝能在下列公开源码/文档中直接指到行或字段；**推断**＝由多个二手来源交叉得出，未独立验证；**未找到**＝公开渠道没有可靠资料。所有"实测/抓包"说法均来自第三方仓库注释，不代表本仓库实测。
- 内部参考：[`docs/标准版API账号登录取流评估.md`](../标准版API账号登录取流评估.md)（2026-12-24，已覆盖标准版协议与本仓库缺口，本笔记不重复展开，只补充 UA/请求头/设备风控/TV/音质权益）。

## 0. 结论速览

1. **标准版不是"换两个常量"**：上游 `MakcRe/KuGouMusicApi` 的标准版 profile 为 `appid=1005`、`clientver=20489`，且 Android 签名盐、`signKey` 盐、`signParamsKey` 盐、RSA 公钥、登录密文参数都随平台切换；与 lite（`3116/11440`）的 token 不通用。
2. **UA 不是固定字符串**：上游仓库里默认 UA 仍是过期的 `...-11083-...`；`kugou_sdk 0.2.5` 明确把 UA 里的 clientver 与 query `clientver` 不一致视为"廉价机器人特征"，其默认模板为 `Android15-1070-{clientver}-46-0-DiscoveryDRADProtocol-wifi`。标准版应保证 UA 内嵌版本号与本次请求的 `clientver` 一致；但真实标准版 20.x 的模块 tag 未经抓包验证。
3. **TV 端官方身份：未找到**任何公开的 TV 版 `appid/clientver/UA` 或取流实现。公开可见的第三方 Android TV 播放器 WhaleBeat 反而直接复用 lite 身份（`3116/11440`）。不要猜测 TV appid（`1014` 只出现在二维码取 key 请求与一篇称其为 Web 的博客里，**不能当 TV 证据**）。
4. **蝰蛇母带的硬门槛是账号权益**：上游 `privilege_lite.js` 注释称 `viper_tape`（以及 `viper_clear`、`viper_atmos`）需要**超级 VIP（suvip）**，概念版 VIP 与 **tvip 都不可播放**（免费歌曲除外）。另有上游文档与 WhaleBeat 注释称 `viper_tape` 返回的流**需要转码**、并非所有歌曲都有。换标准版身份不会自动获得权益。
5. **风险控制**：`kugou_sdk` 与 KugouHook 的逆向资料显示，标准版官方 APP（20.x）对设备身份（mid/uuid/dfid/t1/t2、libj.so）与加固（libtmachine/libtmesec/libtmeshield、FireEye）远比 lite 重；开源实现的标准版登录默认 `t1=0/t2=0` 只是"开源兼容形态"，并非官方真实指纹。实现建议见第 4 节。

---

## 1. 标准版 Android（appid=1005）有来源的事实

### 1.1 平台常量对照

来源：[`util/config.json`](https://github.com/MakcRe/KuGouMusicApi/blob/main/util/config.json)、[`util/helper.js`](https://github.com/MakcRe/KuGouMusicApi/blob/main/util/helper.js)、[`kugou_sdk-0.2.5/src/config.rs`](https://docs.rs/crate/kugou_sdk/0.2.5/source/src/config.rs)。

| 维度 | 标准版 Android（事实，上游默认） | 概念版 lite（事实，本仓库默认） | 备注 |
| --- | --- | --- | --- |
| appid | `1005` | `3116` | 上游 `srcappid=2919` 仅登录 H5 用 |
| clientver（请求层默认） | `20489` | `11440` | `kugou_sdk 0.2.5` 的 Lite 用 `11520`，与 MakcRe 的 `11440` 不同；说明 lite 版本号有漂移，标准版 `20489` 两处一致 |
| Android 请求签名盐 `signature` | `OIlwieks28dk2k092lksi2UIkp` | `LnT6xpN3khm36zse0QzvmgTZ3waWdRSA` | 算法：`md5(salt + 按 key 排序的 k=v 串 + 请求体 + salt)`；对象值先 JSON.stringify |
| `signKey` 盐（取流 `key`） | `57ae12eb6890223e355ccfcb74edf70d` | `185672dd44712f60bb1736df5a377e82` | `md5(hash + 盐 + appid + mid + userid)` |
| `signParamsKey` 盐 | 同标准 Android 盐 | 同 lite 盐 | `md5(appid + 盐 + clientver + data)` |
| RSA 公钥（登录 `pk`、设备注册 `p`、云歌单 `p`） | `PUBLIC_RAS_KEY` | `PUBLIC_LITE_RAS_KEY` | 两套公钥不同；`crypto.js::rsaEncrypt2` 按 `platform` 选 |
| 取流默认 `pid` / `page_id` | `2` / `151369488` | `411` / `967177915` | 见 `song_url.js`、`song_url_auth.js` |
| 取流默认 `ppage_id` | `463467626,350369493,788954147` | `356753938,823673182,967485191` | 同上 |

> `kugou_sdk 0.2.5` 的 `PlatformProfile::Standard` 同样是 `1005/20489`、同一组两个盐、同一组 `pid=2/page_id=151369488/ppage_id=463467626,...`，可视为对 MakcRe 的独立交叉印证（但它是同源开源生态，不算官方文档）。

**事实（签名必须成对）**：上游 `signatureAndroidParams`/`signKey`/`signParamsKey`/`rsaEncrypt2` 全部按 `process.env.platform === 'lite'` 二选一；本仓库 2026-12-24 匿名探针也记录到 `1005 + lite 盐` 与 `3116 + 标准盐` 均返回 `errcode:20006 "err signature"`（见内部评估文档第 6 节）。**appid、clientver、盐、公钥、登录参数必须成组切换。**

### 1.2 默认请求参数与请求头（事实，上游 `util/request.js`）

- 默认 query：`dfid`、`mid`、`uuid`（上游固定 `'-'`）、`appid`、`clientver`、`clienttime`（秒）；有登录态再加 `token`、`userid`。
- 默认 header：
  - `User-Agent`：上游写死 `Android15-1070-11083-46-0-DiscoveryDRADProtocol-wifi`（**注意：这是写死的旧值，标准版/概念版共用**；见 1.3 的修正建议）。
  - `dfid`、`clienttime`、`mid`
  - `kg-rc: 1`、`kg-thash: 5d816a0`、`kg-rec: 1`、`kg-rf: B9EDA08A64250DEFFBCADDEE00F8F25F`（酷狗内部来源标识头；`kugou_sdk` 的 `protocol.rs` 与单测同样带这四个头）
  - 路由头 `x-router` 由各模块声明：网关默认 `https://gateway.kugou.com`；如取流 `trackercdn.kugou.com`、`/v6/priv_url` 用 `tracker.kugou.com`、登录用 `login.user.kugou.com`、用户信息用 `usercenter.kugou.com`、设备注册直连 `https://userservice.kugou.com/risk/v3/r_register_dev`（MakcRe）或 `/risk/v2/r_register_dev`（kugou_sdk，版本差异）。
  - 可选：`X-Real-IP` / `X-Forwarded-For`（仅当转发终端用户真实 IP 时才有意义；不要伪造）。
- `kugou_sdk` 还强调 query 必带 `uuid`（真实应为持久化的设备 uuid，如 `MD5(ANDROID_ID)`），而 MakcRe 固定 `'-'` 只是开源兼容。

### 1.3 User-Agent 格式：证据与推断

**事实（样本）**：

| 来源 | UA 字符串 |
| --- | --- |
| MakcRe `util/request.js` 默认 | `Android15-1070-11083-46-0-DiscoveryDRADProtocol-wifi` |
| MakcRe `module/login_cellphone.js` | `Android16-1070-11440-130-0-LOGIN-wifi`（该文件标准版与 lite 分支共用此 UA） |
| 公开搜索片段（论坛帖，置信度低） | `Android13-AndroidPhone-12129-201-0-User-wifi` |
| `kugou_sdk 0.2.5` 默认模板 | `Android15-1070-{clientver}-46-0-DiscoveryDRADProtocol-wifi`，即标准版 `Android15-1070-20489-46-0-DiscoveryDRADProtocol-wifi`；Lite `Android15-1070-11520-46-0-...` |

**事实（`kugou_sdk` 的逆向说明，`src/client.rs`、`docs/protocol/login.md`）**：官方客户端按 `OS / channel / clientver / module` 拼 UA；UA 中内嵌的版本号**必须**与 query `clientver` 一致，历史硬编码 `11083` 与 Standard `20489`、Lite `11520` 都不一致，是"cheap bot signal"；`DiscoveryDRADProtocol` 是开源占位模块名，真实模块名应通过抓包替换（如登录用 `LOGIN`）。

**推断（未验证）**：UA 形状大致为 `Android{系统版本}-{渠道/机型代号?}-{clientver}-{内嵌构建号?}-0-{协议/模块名}-{网络}`；`1070` 是渠道/设备段还是固定值、各模块真实 tag 与第四段数字，目前没有标准版 20.x 抓包可证。**标准版 1005/20489 的 UA 建议以"模板 + 每请求模块 tag"实现，并保证嵌入 `20489`；真机抓包后覆盖为真实值。**

### 1.4 登录 / 续期参数差异（事实，上游 `module/login*.js`）

| 流程 | 上游文件/端点 | 标准版形态 | lite 形态 |
| --- | --- | --- | --- |
| 密码登录 | `login.js` → `POST /v9/login_by_pwd`（gateway + `x-router: login.user.kugou.com`） | 同一请求体结构：`plat:1, support_multi:1, clienttime_ms, t1: 固定长 hex, t2: 固定长 hex, t3:'MCwwLDAsMCwwLDAsMCwwLDA=', dev: cookie.KUGOU_API_DEV, username, params: AES(...), pk: RSA(...).toUpperCase()`；差异在 RSA 公钥与请求层默认 appid/clientver/盐 | 同左；`t1/t2` 也是固定长 hex（不是运行时生成的 AES 指纹） |
| Token 续期 | `login_token.js` → `POST http://login.user.kugou.com/v5/login_by_token` | `p3 = AES({clienttime: 秒, token}, key=90b8382a1bb4ccdcf063102053fd75b8, iv=f063102053fd75b8)`；`t1=0, t2=0, t3=固定`, 不带 `dev`；body: `dfid, p3, plat:1, t1, t2, t3, pk, params, userid, clienttime_ms` | `p3` 用 lite key `c24f74ca...`/iv `adc01946...`；`t1/t2` 用 lite AES 运行时生成；额外带 `dev` |
| 手机验证码登录 | `login_cellphone.js` → `POST https://loginserviceretry.kugou.com/v7/login_by_verifycode`，header `support-calm: 1` | `t1=0, t2=0, t3=固定`；**不发** `dfid/dev/gitversion`；`key=signParamsKey(dateTime)` 用标准盐；`pk` 用标准公钥 | 发 AES `t1/t2`、`dfid`、`dev`、`gitversion:'5f0b7c4'` |
| Token 落地 | 各登录模块成功后从 `secu_params` 解密并写 cookie | 两版都写 `token/userid/vip_type/vip_token`（部分还写 `t1`、`dfid`） | 同左 |

- **事实**：README 明确写"注意不同版本的平台的 token 是不通用的"。
- **推断**：`vip_token`/`vip_type` 与签发身份绑定，标准版取流必须用标准版登录返回的 `vip_token/vip_type/token/userid`；把 lite 登录返回的 vip_token 塞进标准版 `1005` 的 `/v6/priv_url` 大概率被拒（与内部评估文档"按 token 签发身份校验 appid"的结论一致，未在新身份上实测）。
- **注意**：MakcRe `login_cellphone.js` 在标准版下仍带 `Android16-1070-11440-...-LOGIN-wifi`，与其自身 `config.json` 的 `20489` 矛盾，应视为上游遗留瑕疵而非标准版真实 UA；是否影响风控未验证。

### 1.5 标准版更严的风控：设备身份与加固（事实：第三方逆向资料）

来源：[`kugou_sdk 0.2.5 docs/protocol/login.md`](https://docs.rs/crate/kugou_sdk/0.2.5/source/docs/protocol/login.md)、[`docs/changelog-recent.md`](https://docs.rs/crate/kugou_sdk/0.2.5/source/docs/changelog-recent.md)、[`src/device.rs`](https://docs.rs/crate/kugou_sdk/0.2.5/source/src/device.rs)、[`daititii/KugouHook docs/REVERSE-NOTES.md`](https://github.com/daititii/KugouHook/blob/main/docs/REVERSE-NOTES.md)。

- 官方设备字段（kugou_sdk 对照官方 Lite/Std jadx 的结论）：
  - `mid = BigInteger(MD5(deviceId), 16).toString()`，十进制字符串（不是 32 位 hex）。
  - `uuid` 由 pref 持久化，常见 `MD5(ANDROID_ID)`；query 必带。
  - `dfid` 由 `POST /risk/v2/r_register_dev`（或 `/v3/r_register_dev`）下发并持久化；空时 `"-"`。SDK 明确说"每次随机 mid/uuid 或不带 dfid 发短信"是风控主因之一，且新设备 + 高码率取流易返回 SSA `20028`。
  - `t1/t2`：官方在 **`libj.so`** 生成（AES-256-CBC；t1 明文 `prev_t1|clienttime_ms`，t2 明文 `guid|MD5(imei)|mac|Build.MODEL|ms`）。MakcRe 与 kugou_sdk 在**标准版**默认填 `t1=0/t2=0` 只是开源兼容写法；kugou_sdk 提供实验选项 `FingerprintMode::LiteAesOnStandard`（把与 libj 同形的 AES t1/t2 用到标准版）以及 `t*_override`；上游未证明这对标准版有效。
  - `dev` 官方为 `Build.MODEL`；`gitversion` 为应用 git 短 hash。
- KugouHook 对标准版 APP（`com.kugou.android` v20.6.4/20.8.8/20.9.x/22.0.0）的逆向：`libFireEye-rqd.so` 主反调试/反 hook，`libfireeye-memory.so` 内存扫描，`libtmachine.so`/`libtmesec.so`/`libtmeshield.so` 设备指纹与加固，另有 `libshadowhook`/`libbytehook`/`libxcrash`；KugouHook 也提到 `kugouid、user_auth、dfid、q36、clienttoken、auth_sign` 等在方法内部生成（`docs/REVERSE-NOTES.md` 约 510 行）。其 `docs/DEVICE-VERIFICATION.md` 主要是广告/会员入口拦截的真机回归记录，**不含登录/取流协议抓包**，只能作为"标准版 APP 有重型加固"的旁证。

**推断**：标准版的"更贴近上游"不是多几个 header 的问题；若用真实标准版账号，至少应做到：稳定且持久化的设备三元组（mid/uuid/dfid）、标准版身份下完成过 `r_register_dev`、每请求 UA 内嵌 clientver 与模块名一致、签名盐/公钥/登录密文整套一致、按真实 IP 透传（如有）。任何"每进程随机设备/每次换 dfid"的做法只会更快触发 20028/SSA。

---

## 2. 取流与高音质（viper_tape）要求

### 2.1 上游实现的三条取流路径（事实，MakcRe `module/song_url*.js`）

| 路径 | 端点/方式 | 关键参数 | 与身份的关系 |
| --- | --- | --- | --- |
| `/v5/url` | `GET https://gateway.kugou.com/v5/url`，`x-router: trackercdn.kugou.com`，`encryptType:'android'`，`encryptKey:true`，`notSign:true` | `album_id, area_code:1, hash, ssa_flag:'is_fromtrack', version:11430, page_id, quality, album_audio_id, behavior:'play', pid, cmd:26, pidversion:3001, IsFreePart, ppage_id, cdnBackup:1, module:'', clientver:11430` + 请求层注入的 `dfid/mid/uuid/appid/clientver/clienttime/signature` + `key=signKey(hash, mid, userid, appid)` | `pid/page_id/ppage_id` 和 `key` 盐随平台；**注意 `version` 与 params `clientver` 在该模块里两版都写死 `11430`，不是 config 的 20489/11440**；外层 query `clientver` 被覆盖后签名用覆盖值 |
| `/tracker/v5/url`（auth 版） | `GET`，路由 `x-router` 未显式设置（默认 gateway）；`song_url_auth_merge.js` 先 `songAuth` 取 `auth` 与 `open_time` 再调用 | `need_m:0, open_time, ptype:0, need_ogg:1, auth, mtype:0, quality, module_id:51, clientver:11561`（同为两版写死）、`page_id/pid/ppage_id` 随平台 | 说明 `auth`/`open_time` 是另一条授权取流通道的输入；本仓库是否实现需另查 |
| `/v6/priv_url`（VIP 高音质优先路径） | `POST http://gateway.kugou.com/v6/priv_url`，`x-router: tracker.kugou.com`，`encryptType:'android'`（外层标准/ lite 盐由请求层决定） | body：`area_code:'1', behavior:'play', qualities:[128,320,flac,high,multitrack,viper_atmos,viper_tape,viper_clear,super], resource:{album_audio_id,collect_list_id:'3',collect_time:ms,hash,id:0,page_id:1,type:'audio'}, token, tracker_param:{all_m:1, auth:'', is_free_part, key: md5(hash + 185672dd44712f60bb1736df5a377e82 + appid + mid + userid), module_id:0, need_climax:1, need_xcdn:1, open_time:'', pid:'411', pidversion:'3001', priv_vip_type:'6', viptoken: vip_token}, userid:'<数字字符串>', vip: vip_type` | `appid` 取 `util/index.js` 导出的平台值（标准版运行即 `1005`）；但 tracker `key` 的盐两版都用 lite 的 `185672...`，`pid` 两版都 `'411'`。cookie 合并 `{dfid}`，带完整登录 cookie |

**关于 `/v6/priv_url` 的重要提醒（推断/未验证）**：
- 上游 `song_url_new.js` 是仓库里唯一带 `viper_tape` 的可执行路径，且它没有 `isLite` 分支，只随 `process.env.platform` 改变 `appid` 与外层签名盐。这说明"标准版 `1005` 也走 `/v6/priv_url`"是上游作者的默认写法，但**没有任何公开抓包证明官方标准版 Android 客户端取母带用的就是它**，也没有本仓库的实网成功记录（内部评估文档第 6 节记录：匿名按上游构造的 v6 探针均得 `20006`，结论为未验证）。
- 若标准版 1005 的 v6 被拒，可对照 `/v5/url` 标准形态（`pid=2/page_id=151369488/key` 用标准 `57ae...` 盐）逐档请求 `viper_tape` 做对比；`kugou_sdk 0.2.5` 的播放默认仍是 `GET /v5/url + x-router: trackercdn.kugou.com + signKey`，未把 v6 列为标准版能力。

### 2.2 `vip_token` / `vip_type` / `pid` / `page_id` 的要求

- **事实（上游代码）**：`song_url_new.js` 从 `params.vip_token || params.cookie.vip_token` 取 `vip_token`，放入 `tracker_param.viptoken`；`tracker_param.priv_vip_type` 固定 `'6'`；`vip` 字段取 `params.cookie.vip_type || params.vipType || 0`；`userid`、`token`、`dfid`、`mid`（cookie `KUGOU_API_MID`）都参与请求或 key。`vip_type` 与 `vip_token` 来自登录响应（标准版登录同样返回这两项，MakcRe 的 `login.js`/`login_token.js`/`login_cellphone.js` 在解出 `secu_params` 后写入 cookie）。
- **事实（上游 `privilege_lite.js` 注释与 `UPSTREAM_QUALITIES`，第三方实测结论）**：`viper_tape` 需要 **超级 VIP（suvip）** 才能拿到 URL；`viper_clear`、`viper_atmos` 同样按 suvip 处理；**概念版 VIP、tvip 不可播放**（免费歌曲不受限，上游会返回待转码的源文件）。`/v2/get_res_privilege/lite` 返回的 `relate_goods` 里，`privilege=0` 为免费可获取，非 0 表示需要会员/付费；`level`：2=128、4=320、5=flac、6=Hi-Res、7=DSD，其它（蝰蛇/多轨）为 0。
- **事实（上游 docs/README 与 WhaleBeat 注释）**：`viper_tape` 仅部分音乐支持，且**该音质需要转码**；WhaleBeat（Android TV 第三方播放器）明确写"母带（`viper_tape`）接口返回的是需要转码的流，本项目没有转码能力，所以没有放进最高优先"。这意味着即便拿到 URL，也未必是可直接播放的成品流，可能需要客户端转码或仅能拿到源文件。
- **推断**：`pid=411` 与 `page_id=1`（`resource.page_id`）在 v6 里是固定值，不随平台；平台相关的 `pid/page_id/ppage_id` 只影响 `/v5/url`、`/tracker/v5/url`。`vip_type` 的数值编码（如普通 VIP、概念版 VIP、tvip、suvip 分别是多少）公开源码未给出完整枚举，需用真实登录响应观察，**不要硬编码除 0/默认以外的值**。
- **未验证**：本仓库没有用真实账号对比过"标准版 1005 登录 + 标准版 vip_token"能否在 `/v6/priv_url` 换到 `viper_tape` 的可用 URL，也没有验证转码后的可播性；不能仅凭 appid 切换承诺母带收益。

---

## 3. TV 版 / 车机版 / 安卓电视版

### 3.1 结论：官方 TV 身份未找到

- 用 GitHub 仓库搜索（`kugou tv`、`kugou tv api`、`kugou_tv`、`kugou android tv`、`酷狗 车机` 等）与公开网页搜索交叉查找，**没有找到**任何公开的官方酷狗音乐 TV 版 API 实现、抓包记录或 `appid/clientver/UA` 资料；也没有找到 TV 版取流接口与手机版不同的证据。
- 网上可见的 `appid=1014`：一份 CSDN 搜索接口文章将其列为"Web 版固定 appid"；上游 `login_qr_key.js` 的二维码取 key 请求用 `appid=1001/1014`、`srcappid=2919`。这些都与 TV 无关，**不能推导出 TV appid**。
- 未找到可靠资料确定 TV 版包名、版本号体系、签名盐是否与手机标准版共用；任何具体的 TV appid（例如猜测 `1014`、`1015`…）都属编造，不应写入实现。

### 3.2 唯一可引用的公开 TV 相关实现：WhaleBeat（第三方，不等于官方 TV 身份）

来源：[`2539421072/WhaleBeat`](https://github.com/2539421072/WhaleBeat)（第三方 Android TV 酷狗播放器，README 自述"酷狗扫码登录、概念版 VIP 播放"），`app/src/main/java/com/whalebeat/tv/data/KuGouClient.kt`：

- 事实：其常量是 `APP_ID = "3116"`、`CLIENT_VER = "11440"`、`ANDROID_UA = "Android15-1070-11083-46-0-DiscoveryDRADProtocol-wifi"`，即**在 Android TV 设备上运行，但用的是概念版 lite 身份**，不是 TV 客户端身份。
- 事实：它同时使用 `clientver=11430` 调 `/v5/url`、`clientver=11561` 调 `/tracker/v5/url`、`appid=1001` + `srcappid=2919` 的二维码登录，以及 `/cloudlist.service/v6/add_song` 等；说明"TV 应用"与"TV 客户端身份"是两回事。
- 事实：其 `AudioQuality.kt` 注释称 `viper_tape` 返回需转码的流，故"最高优先"只到 `viper_clear/hires/flac/...`；它没有使用蝰蛇母带作为默认。
- 推断：这不能证明官方 TV 版不支持母带，只能说明公开第三方 TV 客户端生态普遍复用 lite 身份，且母带的转码门槛是实际障碍。用户"酷狗安卓 TV 版支持蝰蛇母带但曲库不全"的说法与"TV 版有母带入口"并不矛盾，但**无公开来源可核实**。

### 3.3 TV 会员权益的关键差异（来自手机/概念版权益代码的旁证，非 TV 专项资料）

- `privilege_lite.js` 注释明确把 **`tvip`（TV 会员）与概念版 VIP 并列，称二者均不可播放 `viper_tape`，必须 `suvip`（超级 VIP）**。如果该注释结论对 TV 端同样成立，那么"用 TV 端身份登录来听母带"的前提是账号本身持有超级 VIP，而不是 TV 会员；TV 版"支持蝰蛇母带"通常只是客户端 UI 提供了该档位，不等于任何会员都能取流。
- `song_url_new.js` 的 `priv_vip_type:'6'`、`vip: vip_type` 与 `viptoken` 的组合说明服务端会按会员类型判定；用错 `vip_type` 或跨身份 `vip_token` 预计返回无权限/降档，而不是自动给母带。
- **未找到**任何公开资料说明 TV 版请求是否携带不同的 `vip_type`/`vip_token` 字段、是否有专用 `pid/page_id`、或是否走同一 `/v6/priv_url`。

### 3.4 若坚持验证 TV 版：建议的取证路径（推断，未执行）

1. 静态优先：从官方 TV 安装包用 jadx/apktool 查 `AndroidManifest`/`BuildConfig`/assets 里的 `appid`、`clientver`、`channel`、UA 拼接代码，以及 `libj.so`/加密 so 中是否复用标准版盐；这一步不改运行环境、无封号风险，且能直接确认包名与常量。
2. 动态抓包：在**自有测试账号 + 合规测试设备**上，用 mitmproxy 抓 TV 登录、首页、取流；对照本笔记第 1、2 节的字段记录 `appid/clientver/UA/pid/page_id/ppage_id/qualities/vip` 差异。注意官方 APP 有 FireEye/SSL pinning 等加固（见 1.5），Frida 绕过可能违反服务条款并触发风控；如执行需自行评估合规性，且不要用主账号。
3. 只有在拿到并复核 TV 身份的"曲库明显少于标准版/手机端"的实证后，才值得把它作为独立 `PlatformProfile` 接入；按当前公开证据，**更稳妥的是标准版手机身份 1005 负责全曲库与高音质，而不是猜测 TV 身份**。

---

## 4. 对实现的具体建议（不含代码修改）

以下面向"新增标准版 Android 身份（1005/20489）用于更高音质，并与 lite 并存"的实现，均为建议，不是对已实现代码的断言（实现以当前 `src/identity.rs`、`src/request.rs` 等实际代码为准）。

### 4.1 身份建模

1. 建立显式 `PlatformProfile`（至少 `Lite` 与 `StandardAndroid=1005/20489`；TV 身份在拿到抓包前**不要**加入），由它统一给出：`appid`、`clientver`、`android_salt`、`key_salt`、`params_key_salt`、`rsa_public_key`、取流 `pid/page_id/ppage_id`、UA 模板、登录密文/指纹策略。禁止模块层再硬编码 `3116/1005/11440/20489/11430` 混用。
2. 所有签名入口（`signature`、`signKey`、`signParamsKey`、登录 `pk`、设备注册、云歌单）都从 profile 取盐/公钥；任何"appid 1005 + lite 盐"或反向的组合在单测中直接禁止。
3. 凭证按身份隔离：会话/凭证存储增加 `issuer_appid`（或等价标签）；`token/userid/vip_type/vip_token/t1/dfid/mid/uuid/dev/guid/mac` 整套随身份存取。严禁把 lite 会话的 `vip_token/userid/mid` 拼到标准版请求；跨身份请求预期 `20017/20018`。
4. 设备档案（mid/uuid/dfid 及品牌/型号等）建议**每个身份独立一份**并持久化；标准版首次使用先走标准版身份的 `r_register_dev` 获取 dfid 再登录（接口版本 `/v3` 与 `/v2` 在不同上游版本并存，先按现有 `register_dev` 实测择优）。不要每次启动重新随机 `mid/uuid/dfid`。
5. 登录顺序建议：二维码登录（`qrcode_txt` 用平台 appid，QR check 保留 `dev`，web 盐两版共用）优先，因为它不依赖标准版 `t1/t2` 形态；其次密码 `/v9/login_by_pwd`；验证码登录若遇风控，说明当前标准版 `t1=0/t2=0` 的开源兼容形态可能不够，再评估是否采用 `LiteAesOnStandard` 或等待真机抓包，而不是盲目加随机参数。续期 `/v5/login_by_token` 必须与登录同一身份成对切换（标准 AES key/iv、`t1=0/t2=0/t3` 固定、不带 `dev`）。验证码登录按标准版形态：`t1=0/t2=0/t3` 固定、不带 `dfid/dev/gitversion`、`support-calm:1`、`key` 用标准 `signParamsKey`。

### 4.2 UA 与请求头

6. UA 用"模板 + profile.clientver + 每请求模块 tag"生成，例如标准版默认 `Android15-1070-20489-46-0-DiscoveryDRADProtocol-wifi`，登录/取流等模块可覆盖 tag（登录参考 `LOGIN`）；**确保 UA 里的版本号与本次请求 query `clientver` 一致**。不要继续用上游写死的 `11083`（它与 20489 不一致，`kugou_sdk` 已把它当机器人信号）。若后续拿到真实标准版 20.x 抓包，以抓包的真实 OS/渠道/模块字段覆盖模板，不要自行编造 `1070` 的含义。
7. 请求头至少保留：`User-Agent`、`dfid`、`clienttime`、`mid`、`kg-rc:1`、`kg-thash:5d816a0`、`kg-rec:1`、`kg-rf:B9EDA08A64250DEFFBCADDEE00F8F25F`、按接口的 `x-router`；query 保留 `dfid/mid/uuid/appid/clientver/clienttime`（登录态再加 `token/userid`）与 `signature`。`X-Real-IP`/`X-Forwarded-For` 仅在合法转发终端用户自身 IP 时附带。
8. 注意各端点自带的 `clientver` 覆盖：MakcRe `song_url.js`/`song_url_auth.js` 把取流参数 `clientver` 写为 `11430`/`11561`（两版相同），与请求层 profile 的 `20489` 不同；实现时区分"请求层/签名用 clientver"与"业务参数里的 clientver"，以实测为准，不要全局替换。另需审计现有 `standard_signature` 路径里的 `20789` 与 `20489` 并存问题（内部评估文档已列为隐性坑）。

### 4.3 取流与音质

9. 标准版取流先做两条候选路径的 A/B 探针，再定主路径：
   - **候选 A**：`GET /v5/url`，标准 profile 外层签名 + 标准 `signKey` 盐 + `pid=2/page_id=151369488/ppage_id=463467626,350369493,788954147`，`quality` 逐档尝试（含 `viper_tape`）。
   - **候选 B**：`POST gateway.kugou.com/v6/priv_url` + `x-router: tracker.kugou.com`，外层标准 Android 签名盐，`tracker_param.key = md5(hash + 185672... + 1005 + mid + userid)`，`pid:'411'`，其余按 2.1 表。若返回 `20006` 先查外层盐/key 盐/appid，再查 `vip_token` 是否标准版签发、`vip_type` 是否正确；若 `20017/20018` 查 token 身份；若 `20028`/SSA 查设备指纹与 dfid。
10. 音质权益前置判断：在取流前查权益（`/v2/get_res_privilege/lite` 或标准版等价接口），按 `relate_goods` 的 `privilege/status/level` 判断可用档位；`viper_tape/viper_clear/viper_atmos` 标为"需超级 VIP（suvip）"，`tvip`/概念版 VIP 不应显示为可获取。不要通过伪造 `priv_vip_type`、`vip_type`、`vip_token` 或尝试绕过会员校验。
11. 母带结果要做可播性验证：检查返回 URL 的文件头/容器/采样率/位深与是否需要转码（上游注明 `viper_tape` 需要转码）；若返回的是待转码源文件而本仓库/宿主没有转码链路，应在 API 中如实标注（如 `requires_transcode`）或回退到下一档，不要直接把它当普通可播 URL 交给播放器。
12. 错误码分层透出：`20006` 签名/盐/公钥错配；`20017/20018` 登录态与 appid 不匹配；`20028`/SSA 风控；无权限/降档。便于宿主区分"身份没切对"与"账号没权益/被风控"。

### 4.4 TV 身份

13. 在拿到官方 TV 版抓包并复核之前，不新增 TV profile、不猜 appid/clientver/UA；若产品目标是母带，用标准版 1005 账号身份即可，TV 端 UI 复用该会话。若将来确证 TV 身份有独占能力或更宽松的风控，再按 4.1 的模式作为第三个 profile 接入，并单独验证 TV 会员类型与 `viper_tape` 的关系。
14. 若做 TV 抓包，重点记录：`appid`、`clientver`、完整 UA、`pid/page_id/ppage_id`、`/v5/url` vs `/v6/priv_url` vs 其他端点、`qualities` 列表、`vip_type/vip_token` 字段、设备注册端点与 `t1/t2` 是否随版本变化；并把结论回填本文件（标注抓包日期、APP 版本、账号会员类型）。

### 4.5 验证清单（建议）

- 单测黄金向量：标准版 `signature`、`signKey`（1005/20489/标准盐/mid/userid）、`signParamsKey`、登录 `pk`、设备注册 `p`；断言 lite 向量不变。
- 身份隔离单测：lite 凭证发标准版请求应在本地被拒或明确报错，不发出混合请求。
- 实账号 A/B（同一超级 VIP 账号）：标准版登录 → 权益查询 → `/v5/url` 各档 → `/v6/priv_url`；记录 HTTP/errcode/URL 非空/文件头与实际码率。lite 作为对照组。
- 风控观测：固定一个设备档案连续小流量测试，记录是否出现 20028/SSA；不要用压测或频繁切换设备。

---

## 5. 来源清单

| 来源 | 用于本笔记的内容 |
| --- | --- |
| [MakcRe/KuGouMusicApi README](https://github.com/MakcRe/KuGouMusicApi) | 双平台切换说明、token 不通用、免责声明 |
| [`util/config.json`](https://github.com/MakcRe/KuGouMusicApi/blob/main/util/config.json)、[`util/request.js`](https://github.com/MakcRe/KuGouMusicApi/blob/main/util/request.js)、[`util/helper.js`](https://github.com/MakcRe/KuGouMusicApi/blob/main/util/helper.js)（main，2026-12-25 读取） | 平台常量、默认请求头/参数、签名算法、盐 |
| [`module/song_url.js`](https://github.com/MakcRe/KuGouMusicApi/blob/main/module/song_url.js)、[`song_url_auth.js`](https://github.com/MakcRe/KuGouMusicApi/blob/main/module/song_url_auth.js)、[`song_url_auth_merge.js`](https://github.com/MakcRe/KuGouMusicApi/blob/main/module/song_url_auth_merge.js)、[`song_url_new.js`](https://github.com/MakcRe/KuGouMusicApi/blob/main/module/song_url_new.js) | 三条取流路径及参数差异 |
| [`module/login.js`](https://github.com/MakcRe/KuGouMusicApi/blob/main/module/login.js)、[`login_token.js`](https://github.com/MakcRe/KuGouMusicApi/blob/main/module/login_token.js)、[`login_cellphone.js`](https://github.com/MakcRe/KuGouMusicApi/blob/main/module/login_cellphone.js)、[`register_dev.js`](https://github.com/MakcRe/KuGouMusicApi/blob/main/module/register_dev.js) | 标准/lite 登录、续期、设备注册差异 |
| [`module/privilege_lite.js`](https://github.com/MakcRe/KuGouMusicApi/blob/main/module/privilege_lite.js) | viper_tape 需 suvip、tvip/概念版 VIP 不可播、转码、权益字段语义 |
| [docs/README.md（上游）](https://github.com/MakcRe/KuGouMusicApi/blob/main/docs/README.md) 及各版本历史（搜索片段） | `viper_tape` 仅部分歌曲支持且需转码 |
| [`kugou_sdk 0.2.5`（crates.io）](https://crates.io/crates/kugou_sdk/0.2.5) / [docs.rs 源码](https://docs.rs/crate/kugou_sdk/0.2.5/source/) | `config.rs` 平台 profile；`client.rs` UA 模板与"版本一致"说明；`docs/protocol/login.md` 设备身份/t1/t2/libj.so/mid/uuid/dfid/风控；`docs/changelog-recent.md` 风控变更 |
| [daititii/KugouHook](https://github.com/daititii/KugouHook) 的 [`docs/REVERSE-NOTES.md`](https://github.com/daititii/KugouHook/blob/main/docs/REVERSE-NOTES.md)、[`docs/DEVICE-VERIFICATION.md`](https://github.com/daititii/KugouHook/blob/main/docs/DEVICE-VERIFICATION.md)、[README](https://github.com/daititii/KugouHook/blob/main/README.md) | 标准版 APP 适配版本（20.6.4=20649 / 20.8.8=20889 / 20.9.x / 22.0.0=22009）、原生保护库与设备指纹加固、内部认证字段名 |
| [2539421072/WhaleBeat](https://github.com/2539421072/WhaleBeat)（`KuGouClient.kt`、`AudioQuality.kt`） | 第三方 Android TV 播放器实际使用 lite 身份 `3116/11440`；viper_tape 需转码故未作为首选 |
| 公开搜索片段（论坛/CSDN） | UA 样本 `Android13-AndroidPhone-12129-201-0-User-wifi`（低置信度）；`appid=1014` 被称为 Web/二维码参数（**非 TV 证据**） |

> 说明：调研后半段 `web_search`/`web_fetch` 因服务端余额限制不可用，后续事实主要来自直接读取 GitHub API / codeload / crates.io 的公开源码；未做任何实网账号请求。

## 6. 明确未找到 / 未验证的事项

- **未找到**：官方酷狗 TV 版（安卓电视）的 `appid`、`clientver`、`User-Agent`、包名、签名盐、取流接口差异；没有可引用的公开抓包。
- **未找到**：TV 版是否在客户端层支持 `viper_tape`/母带的官方说明或公开实现；仅知道手机/概念版权益代码把 `tvip` 列为不够用（需 `suvip`）。
- **未验证**：标准版 Android `1005/20489` 上线 `/v6/priv_url` 的真实响应、标准版 `vip_token` 与 `1005` 的匹配性、母带 URL 是否可直接播放或必须转码。
- **未验证**：真实标准版 20.x 的 UA 各段含义与各接口模块 tag（`1070`、`-46-`、`DiscoveryDRADProtocol`、`LOGIN` 等只是开源样本/占位）。
- **未验证**：标准版官方 `t1/t2` 的具体取值与 `LiteAesOnStandard` 是否被标准版服务端接受；`kugou_sdk` 对此仅标注为实验性。
- **未验证**：`r_register_dev` 的 `/risk/v2` 与 `/risk/v3` 哪个是当前标准版客户端实际使用（不同上游版本不同）；本仓库现有 `register_dev` 走哪个版本需以实现为准。
- **未验证**：`vip_type` 数值枚举（普通 VIP / 概念版 VIP / tvip / suvip）与标准版登录响应中的真实值；不要硬编码猜测值。

---

## 补记（2026-12-26）：官方 TV APK 逆向已获得确凿 TV 身份

本文件第 0/3 节原先“公开渠道未找到官方 TV 版 appid/clientver”的结论仅针对当时的公开 GitHub/crates 二手资料。2026-12-26 对官方安装包 `KugouTV_v2.1.2_203215_5384e3f2.apk`（包名 `com.kugou.android.tv`）直接做静态逆向，已确认：

- TV 独立身份：`platId`/`appid = 3447`，appkey（Android 签名盐）`= OPoQsVpTBiV9mNVzc5hr5irB6hQNOd2s`，带 TV 自己的 RSA 公钥。
- `clientver`：`versionCode = 10300`；文件名中的 `203215` 是官网渠道 `BUILD_PID` 而非版本号。`SystemUtils.getVersionCode` → `channel/strategy/a.n0` → `v0/a.n0`（仅当 `versionCode >= 4_000_000` 时减 4,000,000）→ 官网包原样使用 `10300`。
- TV 签名 `utils/z3.d`：`MD5(salt + 排序后 k=v（无 &） + salt + post_body)` —— 注意 **`post_body` 拼在尾部盐之后**，与 Player 手机版 `MD5(salt + kv + body + salt)` 不同。
- TV 网络层大量使用动态代理接口 + 配置化 URL（如 `/v2/displaycar/songurl` 直接返回多音质 `songUrl`/`songUrlSq` 等），并内嵌 `com.tencent.karaoketv` 与 `api.kg.qq.com/api/v2/anony_login`。

因此 TV `3447` 与标准版手机版 `1005` 是两套完全独立的客户端身份，不能混入 standard Profile。完整证据、Player 22.0.0 对照及内核改动见 [Player 22.0.0 / TV 2.1.2 工作链路逆向报告](kugou-apk-v22-tv-chain-analysis.md)。
