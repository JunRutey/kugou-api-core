# 酷狗 Player 22.0.0 与 TV 2.1.2 工作链路逆向及标准版内核核对报告

- 报告日期：2026-12-26（Asia/Shanghai）
- 分析对象（均为用户提供的官方分发链接下载的安装包）：
  - **Player（手机标准版）**：`KugouPlayer_201_1_V22.0.0_arm64.apk` → 包名 `com.kugou.android`，`versionName = 22.0.0`，`versionCode = 22009`（`201` 为构建/渠道标识）。
  - **TV（电视版）**：`KugouTV_v2.1.2_203215_5384e3f2.apk` → 包名 `com.kugou.android.tv`，`versionName = 2.1.2`，`versionCode = 10300`（文件名中的 `203215` 为官网渠道 `BUILD_PID`，不是版本号）。
- 方法：apktool 反编译 smali 与资源、`public.xml` 资源 ID 还原、配置类 `<clinit>` 静态解析（`CommonConfigKeys` 2,447 个字段）、默认配置表 `res/raw/a_` 对照、角标 drawable webp 资源解码目视核对。
- **重要边界声明**：
  1. 本次为**纯静态逆向 + 资源核对**，沙箱内无真实用户 token/userid，**未做实网账号抓包或登录态接口调用**。
  2. 文中标注“官方实证”的协议/参数均指可从下列 smali 类、配置键或资源文件直接复核的事实；上游真实响应中的具体字段值仍以真实账号运行 `user_vip_detail_dual_live_probe` 探针实测为准。

---

## 1. 两套应用身份与基础加密/签名机制对照

| 维度 | Player V22（`com.kugou.android`） | 内核 `Platform::Standard` / `Lite` | TV v2.1.2（`com.kugou.android.tv`） |
| --- | --- | --- | --- |
| `appid` / `platId` | `1005`（配置 `listen.usersdkparam.appid` = `V11`） | Standard `1005`；Lite `3116` | **`3447`**（独立 TV 身份） |
| `clientver` | `SystemUtils.A4` = `PackageInfo.versionCode` = **`22009`**（代码动态读取） | Standard `20489`；Lite `11440`（请求层默认） | `versionCode` 经渠道策略 `n0(I)` 映射后 = **`10300`**（官网包） |
| Android 签名盐（appkey） | `OIlwieks28dk2k092lksi2UIkp`（`listen.usersdkparam.appkey` = `X11`） | 与 Standard 完全一致；Lite 为 `LnT6xp...` | **`OPoQsVpTBiV9mNVzc5hr5irB6hQNOd2s`** |
| 取流 `key` 盐（`sign_key_salt`） | `57ae12eb6890223e355ccfcb74edf70d`（`listen.storagemodule.tracker_pidversion_sercret` = `td1`） | Standard `57ae12...` 一致；Lite `185672...` | TV 自有 tracker 配置（未混入本次内核改动） |
| RSA 公钥 | `listen.usersdkparam.apprsa`（`a21`），与内核 Standard RSA 公钥一致 | Standard 一致；Lite 用 `PUBLIC_LITE_RAS_KEY` | TV 独立 RSA 公钥 |
| RSA 算法（`p` / `pk` 密文） | `gr3/k0.c`：`RSA/ECB/NOPADDING`，明文放 `byte[0x80]` **offset 0 右侧补零**，加密后大写 hex | `crypto_rsa_encrypt` → `rsa_raw_encrypt` **与官方逐字节等价** | 同类 RSA 机制（公钥不同） |
| Android query/body 签名 | `Utils.w`/`Utils.t`：**`MD5(salt + sorted_kv_no_ampersand + bodyJson(非空时) + salt)`** | `signature_android_params_for` **与官方完全一致** | `utils/z3.d`：**`MD5(salt + sorted_kv_no_ampersand + salt + post_body)`**（注意 `post_body` 在尾部盐**之后**） |

### 1.1 Player 关键签名/参数 smali 证据

- `com/kugou/common/network/Utils.smali`：
  - `Utils.z(map)`：key 排序、跳过空 key、拼 `k=v` **不带 `&`**。
  - `Utils.r(str, salt)`：`salt` 为空时取 `X11`（`OIlwieks...`），计算 `MD5(salt + str + salt)`。
  - `Utils.w(salt, map, body)` → `Utils.t`：`MD5(salt + sorted_kv + bodyJson(非空) + salt)`。
- `com/kugou/common/network/ParamGenerator.smali`：
  - `ParamGenerator.W()`（内部调 `X(-1)`）写入：`clienttime`（**秒**，`SystemUtils.f0()`）、`mid`、`dfid`（空则 `"-"`）、`uuid`（pref `0x27` 或 `"-"`）、`appid`（`SystemUtils.A0()` = 1005）、`clientver`（`SystemUtils.A4` = `versionCode`）。
  - 链式 `B0("")`（设盐为空→默认 appkey）→ `C0("", "")` 内部完成 `signature` 注入。
- `gr3/f.smali`：`f(J, salt, I, String)` = `MD5(arg0 + salt + clientver + data).toLowerCase()`（`signParamsKey`）。
- **内核核对结论**：`Ctx::send` 在 `opts.identity` 为 `None` 时注入 `ctx.identity`，`create_request` 合并 `dfid/mid/uuid/appid/clientver/clienttime(秒)/token/userid` 后统一算 Android 签名，公式与 Player `Utils.w` 一致（内核额外带上非空 `token`/`userid` 到 query 时会一并参与签名，不破坏签名校验）。RSA raw NOPADDING 右补零实现也一致，无需重写请求层。

### 1.2 TV 版本号映射与签名差异

- `SystemUtils.getVersionCode` → `channel/strategy/a.n0(versionCode)` → 策略接口 `channel/strategy/i.n0(I)I`：
  - 基类 `channel/base/a.n0` 原样返回参数；
  - `v0/a.n0` 仅在 `versionCode >= 4_000_000 (0x3d0900)` 时减去 4,000,000；
  - 官网包 `versionCode=10300` 原样作为 `clientver`。
- `utils/z3.d(salt, Hashtable)`：先取出并移除 `"post_body"`，计算 `MD5(salt + z3.e(params, "=") + salt + post_body)`（`z3.e` 排序后以 `=` 拼 `k=v` 不带 `&`）。
- TV 网络架构与 Player 差异很大：`com/kugou/ultimatetv` 大量使用动态代理接口（方法名混淆为 `kga` 等 + `@Header("signature")`），由代理按方法分发到配置 URL（如 `ultimatetv/api/kgu.smali` 中的 `/v2/displaycar/songurl`），返回实体直接带 `songUrl`/`songUrlSq`/`songUrlHq`/`songUrlVcq` 等多音质 URL 及 `UserInfoV2.vipInfoList`；同时内嵌 `com.tencent.karaoketv`（KTV/车载融合）与 `api.kg.qq.com/api/v2/anony_login`。
- **结论**：TV `3447` 是独立于 standard `1005` 的身份与 API 体系，不能直接塞进 `Platform::Standard`，因此本次只核对并修正 Standard/Lite，不新增 TV Profile。

---

## 2. Player V22 会员（VIP/SVIP）查询主链路 —— 本次核心定论

### 2.1 官方默认走 V3，不是概念版 `get_union_vip`

1. **全包检索**：Player V22 全部 smali 与默认配置 `a_` 中均**不存在** `/v1/get_union_vip`，也不存在 `busi_type=concept`（仅 `busi_type` 作为字段名在其他上下文出现，未见概念版联合会员调用）。这从官方客户端层面证实：用 `get_union_vip?busi_type=concept` 查标准版会员是上游 JS 仓库的折中做法，不是标准版官方 App 的真实主链路。
2. **入口与灰度开关**：
   - 类：`com/kugou/common/useraccount/protocol/m.smali`（`UserInfoGetUtils`）。
   - `m.e` = `useVipInfoV3`：在 `m$b.<init>` 中通过 `m.h(this, !q1.W1())` 设置。`q1.W1()` 查配置 `listen.switchparam.vip_config` 是否含 `"disableUpdateVipInfo"`。
   - 默认配置 `KGConfigKeys.t3`（`listen.switchparam.vip_config`）值为：
     `exceptionPlayVipSong|disableTimerCheckTonePacket|disableTask211581|disableCacheVip|disableQueueOnlySwitchSong|disbleFragmentFix|jumpVipPage|cloudSongAsyncFee`
     —— **不含 `disableUpdateVipInfo`，也不含 `disableUseVipInfoV3`**。
   - 因此官方默认 **`m.e = true`（走 V3）**，且 `m$b.r = !q1.V1()`（`disableUseVipInfoV3`）也为 `true` 作为 V2 分支；`m.f` = `infotype` 默认 `f0.b = 1`。
3. **V3 / V2 端点与配置键**：

   | 用途 | 配置字段 → 配置键 | 默认 URL | 代码硬编码 fallback |
   | --- | --- | --- | --- |
   | **V3（官方默认主用）** | `VipConfigKeys.vz1` → `listen.vip.user.vipinfo_v3` | **`https://gateway.kugou.com/vipos/v1/vip_info/detail/query`**（带 `{...}` 后缀标记） | 见 `m$b.getUrl()` |
   | **V2（回退）** | `CommonConfigKeys.w21` → `listen.vip8.user.vipinfo_v2` | **`https://gateway.kugou.com/vip/user/vipinfoV2`** | `https://vip.kugou.com/user/vipinfoV2` |
   | 旧版 VIP info（未作主链路） | `v21` = `http://vip.kugou.com/user/vipinfo`、`t21` = `http://userinfo.user.kugou.com/get_vip_info` | — | — |

4. **请求方式、Header 与参数（`m$b.getGetRequestParams` 的 `:cond_3` 分支）**：
   - 方法：**`GET`**，无 POST body；Header 带 **`KG-TID: 524`**。
   - URL 参数 = `W()` 基础参数 +：
     - `kugouid`：用户 ID（long）；
     - `clientappid`：复用 `appid`（1005）；
     - `clienttoken`：token；
     - `clientver`：经 `Z()` 重设；
     - `infotype`：1；
     - `level_flag=1`、`tone_flag=1`、`tone_packet=1`、`nameplate_flag=1`、`fancy_flag=1`；
   - 随后 `B0("")` → `C0("", "")` 内部加入 `signature = MD5(appkey + sorted_kv + appkey)`（无 body）。
5. **响应解析（`m$c.r`）**：
   - 根 `status`（int）== 1 时解析 `data` JSON 对象；
   - 读取 `userid`、`vip_type`（`getInt` → 写入 `UserData.r`/`N2`）、`vip_begin_time`、`vip_end_time`、`svip_end_time`、`m_type`、`y_type`、`m_end_time`、`tone_info` 等；
   - 并调用 **`gr3/m0.e0(user, data)`** —— 直接从 `data` **顶层**读取 `svip_level`、`svip_score`、`user_type`、`user_y_type`、`su_vip_*`。
6. **另一个易混淆接口 `VipInfoProtocol`**：
   - `https://gateway.kugou.com/kugouvip/v1/vip_userinfo` 返回 `data: List<VipData>`，含 `product_type`（如 `tv`、`voicebox`）——它是多设备/IoT 业务会员**列表**，不是主账号 SVIP 等级的主数据源。

### 2.2 `user_type` / `vip_type` / `svip_level` 精确语义与官方角标铁证

#### A. 字段读取层级（`gr3/m0`）

- `gr3/m0.f0(user, p1, p2, bool)`：从 `p1` 读 `svip_level`/`svip_score`/铭牌字段，从 `p2` 读 `user_type`/`user_y_type`/`su_vip_*`。
  - `e0(user, obj)` 传 `(obj, obj)` → 同对象读取（V3/V2 `m$c` 与 `/v3/get_my_info` 的 `t$b` 均用此方式）；
  - `g0(user, obj)` 传 `(obj, obj.optJSONObject("vipinfo"))` → `user_type` 等从 **`data.vipinfo`** 子对象读；`LoginHistoryUserManager` 也从 `vipinfo` 读 `vip_type`、`user_type`、`svip_level`（默认 -1）、`svip_score`。
- 因此内核 summary **同时检查 `data` 顶层与 `data.vipinfo`** 是完全贴合官方两种读取路径的。

#### B. `user_type` 位掩码（`com/kugou/android/useraccount/vippage/b2.smali`）

前置 `b2.a(I)` = `p0 >= 0`。各判定方法及日志名：
- `e`/`j`：`& 1`（日志 `musicPkg`）；
- `f`/`k`：`& 8`（日志 `sVIP`）；
- `g`/`l`：`& 2`；
- `h`/`m`：**`& 16`（日志 `superSVIP`，超级 VIP）**；
- `i`：`& 0x100`。
- `b2.d()[I` 返回 `[类型码, svipLevel]`：`user_type&16` → 类型码 `2`，`user_type&8` → `1`，否则 `0`；`svipLevel` 负值截为 0。

#### C. `vip_type` 类型码规则（`gn5/o.smali` + `gn5/n.smali`）

- `gn5/o.d(x)` = `x in 1..=4`；
- `gn5/o.e(x)` = `x == 6`（独立专用判定方法，被 Viper HiFi/魔法音效权益类通过 `localviptype` 调用）；
- `gn5/o.f(x)` = `x in {1,2,3,4,6}`（**明确排除 `5`**；`vh3/a.smali` 亦用 `vip_type != 0 && vip_type != 5`）；
- `gn5/n.b(vipType, p1)`：`p1 in {2,3}` → `6`；`p1` 非 2/3 时 `vipType in 1..=4` → `1`，其余（含 `vipType==6`）→ `-1`（不走普通 VIP 分支）；
- `CommonSettingPrefs.m7()` = `getInt("localviptype", 0)`，由 `rl3/f` 用 `UserData.G1()`（即 `data.vip_type`）写入；`LoginHistoryUserManager` 中 `vip_type == 6` 分支 `setVipStatus(1)`，其余按对应分支处理。
- **推论**：`vip_type` 是类型码，**`5` 不是普通音乐 VIP**（内核若写 `vip_type > 0 → vip` 会把 `5` 误判为会员，本次已修掉）。

#### D. 官方 UI 角标绘制与 PNG 目视铁证（证明 `svip_level` 就是官方标准版 `SVIP N` 的 N）

1. `rn5/f.a(pkgType, vipType, yType, userType, userYType, svipLevel, svipScore, ...)` 选角标 mode 优先级：
   - `user_type & 16` 最优先：`user_y_type & 16` 选 **mode 3**（`m0.G`），否则选 **mode 2**（`m0.u`）；
   - 其次 `y_type in {2,3}` → **mode 1**（`m0.I`）；
   - 再其次 `vip_type in 1..=4`（`gn5/n.b == 1`）→ **mode 0**（`m0.w`）。
2. `gr3/n0.m` → `gr3/o0.k` 用 `o0.b(mode)` 取底图，再按 `clamp(svip_level, 1, 9)` 从数字数组叠等级角标。
3. 解出 `res/drawable-xxhdpi/*.webp` 合成深灰底放大目视确认：
   - mode 0（`huo.webp`）= 菱形标 + **`VIP`**；
   - mode 1（`hus.webp`）= **`VIP 年`**；
   - mode 2（`hz3.webp`，对应 `user_type & 16` 超级 VIP）= 皇冠标 + **`SVIP`**（叠加 `svip_level` 数字后显示 **`SVIP 3`**）；
   - mode 3（`hz7.webp`）= **`SVIP 年`**。

> 这组证据把 P0-3 的争议闭环了：官方代码里的 `superSVIP`（`user_type&16`）在官方 UI 上画成皇冠 **`SVIP N`**，`N` 正是 `svip_level`；`vip_type=6` 是它的类型码而非等级。`svip_level`/`svip_score` 是标准版官方正在使用的字段，不是概念版独有。

---

## 3. Player V22 `/user/info`（用户信息）官方协议

类：`com/kugou/common/useraccount/protocol/GetUserInfoProtocol.smali`（Retrofit 接口 `IGetUserInfoService`）。

- 配置键：`CommonConfigKeys.r21` = `listen.relation.url.get_my_userinfo_v2` → 默认 **`https://relationuser.kugou.com/v2/get_my_userinfo{-343873649}`**（代码硬编码 fallback `http://relation.user.kugou.com/v2/get_my_userinfo`；v1 配置 `q21` = `http://relation.user.kugou.com/v1/get_my_userinfo`）。
- HTTP 形态：`@POST` + `@QueryMap` + `@Body`，`Content-Type: application/json`。
- **Query**：`ParamGenerator.W()` 基础参数 + **`plat="1"`** + `signature`。
  - 签名：`Utils.w(B0()盐, queryMap, bodyJson)` = `MD5(appkey + sorted_kv(query) + bodyJson + appkey)`（body 参与签名，位于两盐之间）。
  - 官方 query 不单独塞 `token`/`key`（鉴权在 body 的 RSA `p` 里）。
- **Body 根字段只有 3 个**：
  ```json
  {"userid": <long>, "p": "<RSA大写hex>", "source": 0}
  ```
  - `p` 的明文 JSON 为 `{"clienttime": <秒级ct>, "token": "<token>"}`；
  - `ct` 直接从 query map 的 `clienttime` 字符串解析（`r5.j1`），**保证 query 与 `p` 内的 `clienttime` 是同一个秒级时间戳**。

内核原 `/user/info` 不分身份一律走 v1、且 `p` 里用毫秒 `clienttime` 而 query 用秒（不一致）。现已改为 Standard 严格走上述 V2（`user_info_standard_v2_options`），Lite 保留 v1 原样。

---

## 4. Player V22 `/v5/url` 取流链路核对

类：`com/kugou/common/filemanager/protocol/k.smali`、`d.smali`（继承 `network/protocol/f`）、`UrlRequestor.smali`、`v.smali`。

- 对 `CommonConfigKeys.zh1`（`listen.storagemodule.tracker.url_v5` = `http://trackercdn.kugou.com/v5/url|http://tracker.kugou.com/v5/url`）发 **`GET`**（POST body 为 null），Header 来自 `v.a(Z)`（含 `KG-DEVID`、`KG-CLIENTTIMEMS`、TMEShield 头等），业务参数放在 `mParams`。
- `pidversion`：`CommonConfigKeys.sd1` = `listen.storagemodule.tracker_pidversion` = **`3001`**。

| 参数 / key | 免费参数 `UrlRequestor.v(Z)`（`getFreeUrlParams`） | 付费/会员参数 `UrlRequestor.n(Z)`（`getChargeUrlparams`） |
| --- | --- | --- |
| `cmd` | `p(q, false)`（`21` 或 `25`） | `p(q, true)`（`22` 或 `26`） |
| `key` | **`MD5(hash + td1_secret)`**（为空 fallback `MD5(hash + "kgcloudv2")`），**不含 appid/mid/userid** | **`MD5(hash + secret + appid + mid + userid)`**（fallback `MD5(hash + "kgcloudv2" + appid + mid + userid)`） |
| `version` | `clientver`（`SystemUtils.A4`） | `clientver`（`SystemUtils.A4`） |
| 其他 | `hash`、`pidversion`、`pid=2`、`userid`、`token`、`behavior="play"`、`appid=1005`、`dfid`、`ssa_flag="is_fromtrack"` | `pidversion`、`pid=2`、`appid`、`mid`、`version`、`token`、`vipType`、`userid`、`ssa_flag="is_fromtrack"` |

**与内核 `src/modules/song_url.rs` 对照结果**：
- 内核 Standard 的 `pid=2`、`pidversion=3001`、`encrypt_key(true)`（即 `MD5(hash + 57ae... + appid + mid + userid)`）与官方**付费取流**公式一致。
- **发现并修复的差异**：内核原先对 Standard 也硬编码 `"version": 11430` 和 `"clientver": 11430`（`11430` 来自概念版上游 JS）。官方 `version` 等于 `clientver`。现已改为 `stream_clientver(identity)`：Standard = `identity.clientver_num()`（20489），Lite 保持 `11430`。
- 备注：官方免费取流的 `key=MD5(hash+secret)` 与内核当前付费 key 公式不同；内核 `/song/url` 一直按付费/会员形态构造，本次未改变该语义（避免免费歌曲误判权益分支）。

---

## 5. 内核改动清单（与逆向结论一一对应）

1. **`/user/vip/detail`（`src/modules/user.rs`）**：
   - `Platform::Lite`：`GET https://kugouvip.kugou.com/v1/get_union_vip?busi_type=concept` 完全不变，不触发后备。
   - `Platform::Standard`：
     - 主查 V3 `GET https://gateway.kugou.com/vipos/v1/vip_info/detail/query`（`KG-TID: 524`，参数含 `kugouid/clientappid/clienttoken/clientver/infotype=1/level_flag=1/tone_flag=1/tone_packet=1/nameplate_flag=1/fancy_flag=1`，无 `busi_type`）；
     - V3 HTTP/业务失败或 `data` 非对象时回退 V2 `GET https://gateway.kugou.com/vip/user/vipinfoV2` 作为主响应；V2 也不可用时保留 V3（V3 无可用 `data` 则原样返回，V3 网络层 `Err` 仍按原语义向上传递）；
     - 主响应 `svip_level` 或 `svip_score` 非正值（含 `vipinfo` 检查）时，依次用 `/v3/get_my_info`（标签 `user_detail`）和 `/user/info`（标签 `user_info`，仅当 `svip_level` 仍缺失时调用）补齐 summary，不改原始字段。
2. **规范化 summary 规则**：
   - 字段查找顺序：主响应顶层 → 主响应 `vipinfo` → 后备顶层/后备 `vipinfo`。
   - `suvip`：`user_type >= 0 && (user_type & 16) != 0` 或 `vip_type == 6`。
   - `vip`（非 suvip 时）：`vip_type in 1..=4` 或 `m_type in 1..=4` 或 `is_vip == 1` 或 `user_type & 8 != 0`（Lite 额外保留概念版 `busi_vip` 生效项）。`vip_type=5` 不再误判。
   - `level`：仅 `is_member && svip_level > 0` 输出；`level_source` 精确记录来源路径（如 `svip_level`、`vipinfo.svip_level`、`user_detail.svip_level`、`user_info.vipinfo.svip_level`）。`growth_score` 仅正值输出。绝不写 `vip_level`。
3. **`/user/info`**：
   - Standard：`user_info_standard_v2_options`（`POST https://relationuser.kugou.com/v2/get_my_userinfo`，query `plat=1` + 同一秒级 `clienttime`，body `{userid, p, source:0}`，`p = rsa_pk_upper({clienttime: ct秒, token})`）。
   - Lite：原 v1 分支不变。
4. **`/song/url`**：Standard 的 `version`/`clientver` 改为 `identity.clientver_num()`（20489），Lite 保持 `11430`。
5. **测试与文档**：
   - 新增合成脱敏 fixture `tests/fixtures/vip_info_detail_v3_standard_sample.json`（注明非实网抓取）。
   - `user.rs::vip_detail_tests` 扩充至 15 项（含用 `tiny_http` 本地服务验证 V3/V2 实际发出的 URL/header/query 签名，以及 `/user/info` V2 实际发送 body 字节与独立重算 MD5 签名一致）。
   - 实网探针 `tests/smoke.rs::user_vip_detail_dual_live_probe` 兼容输出 `vipinfo.svip_level/svip_score` 并脱敏 `clienttoken`。
   - `README.md`、`docs/release-notes-v0.3.0.md`、`docs/research/tv-standard-identity.md`（TV 身份补记）同步更新。

---

## 6. 未实测/待真实账号确认项与宿主配合事项

1. **`clientver` 差异**：官方 Player 22.0.0 的 `versionCode` 为 `22009`，而内核 Standard Profile 沿用开源生态的 `20489`（UA 同步为 `...-20489-...`）。`create_request` 与 UA 内部一致，但上游 `gateway.kugou.com/vipos/...` 是否对旧 `clientver` 做功能降级或返回不同字段（例如对 `infotype`/`level_flag` 的响应裁剪），必须用真实标准版 SVIP3 token 实测。
2. **真实响应字段核对**：请使用标准版 SVIP3 与概念版账号分别运行：
   ```bash
   KG_LIVE=1 KG_TOKEN=<token> KG_USERID=<uid> KG_DFID=<dfid> KG_MID=<mid> \
     cargo test --test smoke user_vip_detail_dual_live_probe -- --ignored --nocapture
   ```
   重点核对 V3/V2 实际返回的 `vip_type`、`user_type`、`svip_level`、`svip_score` 是在 `data` 顶层还是 `data.vipinfo`，以及是否需要调大 `clientver` 至当前官方版本。
3. **风控与指纹**：Player 22.0.0 请求头带 TMEShield/安全 SDK 相关头，登录参数有 `libj.so` 指纹；内核当前不含真实指纹生成，切勿用主账号高频压测。TV 链路若未来要支持，需新增独立 `Platform`（`appid=3447`、独立盐/公钥、`clientver` 策略、TV 签名 post_body 位置及 TV 专属端点），不能复用 `1005` 盐签名。
4. **宿主 md3Music 必改**：
   - `kugou_models.dart`：删除 `vip_level ?? vip_type`，改读 `data.membership_summary`（保留 `vipType`/`svipLevel`/`svipScore` 原始字段）。
   - `saver_account_stats.dart`：`saverMembershipLevelText` 根据 `member_type`/`level` 生成文案（`suvip` 且 `level` 非空 → `SVIP $level`；`level` 为 `null` → “暂无数据/未开通”，绝不出现 `SVIP 0`/`VIP 6`）。
   - 同步更新 `saver_account_stats_test.dart` 中 `vipLevel: 6 → 'VIP 6'` 的旧断言。
