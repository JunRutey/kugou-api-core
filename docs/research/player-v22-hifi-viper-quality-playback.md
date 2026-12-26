# 酷狗标准版（Player V22.0.0）HiFi 以上音质与蝰蛇音效播放链路逆向研究报告

> 研究日期：2026-12-26
> 分析样本：`KugouPlayer_201_1_V22.0.0_arm64.apk`（`com.kugou.android`，22.0.0 / `clientver=20489` / `appid=1005`）
> 方法：apktool 反编译 smali 静态阅读 + 原生 `.so` 字符串/JNI 符号分析。样本中大量方法带腾讯 `SwordProxy` AOP 插桩，本报告引用前均已剥离插桩头、核对 `:cond_0` 之后的真实指令。
> 边界声明：本报告为**纯静态逆向结论**，未使用真实 SVIP 账号做在线抓包或实网取流验证；涉及服务端下发的灰度开关、权益参数与模型/库下载 URL 以客户端内置默认值和代码逻辑为准，线上运营配置可能动态调整。

---

## 一、核心结论速览

1. **“HiFi 以上音质”不是单一档位，而是一组彼此独立编码、独立哈希、独立可用性位掩码的资源档位**。官方 Player 里 `flac`（无损）、`high`（Hi-Res 一档）、`super`（Hi-Res 二档，内部枚举 `QUALITY_HIFI_SUPER`）、杜比、索尼 360RA，以及蝰蛇全家（全景声 `viper_atmos`、全景声 3.0 `viper_atmos3`、母带 `viper_tape`、超清 `viper_clear`、蝰蛇HiFi `viper_hifi`）各自有 `type` ID 与 `/v5/url` 的 `quality` 字符串。
2. **“蝰蛇音质档位”与“蝰蛇音效市场预设”是两个维度，但在原生播放器里会交汇到同一条 36 槽位 DSP 效果链**（`KGCoreEffectController`，smali `an3/c`）。选到某个蝰蛇音质，不只是换一条音频 URL：
   - **蝰蛇母带（30）**：开启原生 **Viper Natural Sound（VNS）** 链路，优先 **192kHz / 16bit 立体声**输出（不支持则回退 **96kHz**），输出格式设为 **Float32**，默认 FX 策略 `listen.switchparam.master_fx_policy`（默认 `0x12`=后级限幅+48kHz 高频补偿重采样），并**主动关闭 DRL 动态范围限制器**以保护母带动态；默认限制倍速/变调。
   - **蝰蛇HiFi（53）**：在本地/边下边播缓存就绪（`isCacheFile`）时**开启 `DRLEffect`（动态范围限制/LUFS 响度处理，tag `0x64726c65`）**，播放格式设为 **Float32** 并走 `audioType=5` 高规格输出通道。
   - **蝰蛇超清（33，界面亦称“端侧超清”）**：核心是**端侧神经网络超分辨率（Super Resolution）重建到 96kHz**。省流标记（`-bws`）开启时走 `quality="viper_clear2"` 取流（服务端按 FLAC 容器下发），播放本地/缓存就绪时开启 `SRFlag(1, 96000, 3)`、加载 `modelType=4` 的 **`srnet_mbv3_96khz...dla` 模型**（SRNet / MobileNetV3 骨干），并设置 **RTF 实时率降级保护**（`maxrtf=0.7, count=3`，连续 3 次实时率超阈值自动降级）。模型按 SoC 平台（内置默认 `9400`/`9500` 两组）云端下发 zip，做 MD5 校验和**实机模型跑分测试**后才使用。
   - **蝰蛇全景声（9）/ 全景声3.0（99）**：全景声走独立全景声编码流 + 多声道/环绕 DSP（`ViPERAtomsSurroundEffect`、`libvipermcs.so`、`libviperupmix.so` 动态上混库）；**全景声 3.0 走 `audioType=15`（Multi-Stream Audio 多流解码）+ 动态下发的 Panoramic 3.0 渲染 SDK（`libpanoramic3p0.so`）+ 声道布局 XML（立体声/5.1/7.1/7.1.4）+ `pano_data.bin`**，输出采样率 48kHz。Panoramic 运行时未安装就绪或自检失败会**直接回退到全景声 9**。
3. **会员权益矩阵清晰分层**：
   - 无损 `flac`(3)：默认普通音乐会员（`m_type`/`user_music_type` 在 1..4）即可听；
   - Hi-Res `high`(4)：默认 `vip_type == 6`（超级 VIP 类型码），灰度可切到 `user_type & 16`；
   - **所有蝰蛇音质（9/99/30/33/53）与杜比、索尼 360RA 默认 tier 均为 3，要求 `user_type & 16 != 0`（超级会员）**。
   - 资产权益包兜底：`vip_type == 6` 且资产开关开启时，读取 `vip_assets_expand_info.user_right_type` 位掩码——**bit0(1)=母带、bit1(2)=超清、bit2(4)=全景声（含 3.0 映射为 9）**；**蝰蛇HiFi(53) 不在该位掩码兜底范围内**。
4. **官方回退链是带灰度开关与哈希/位掩码校验的资源图，不是简单线性表**：`全景声3.0(99) → 全景声(9) → super(5) → Hi-Res(4) → flac(3) → 320(2) → 128(1)`；而 **母带(30) 与超清(33) 互为回退**，二者都不可用时落到 **蝰蛇HiFi(53)**，53 再不可用时代码指向索尼 360RA L3(`74`) 分支继续下退。
5. **对 Rust 服务内核与宿主 App 的现实边界**：母带 VNS DSP、蝰蛇HiFi DRL、超清 SR 模型推理、全景声 3.0 多流渲染、USB 独占/DSD 全部位于 **App 端原生播放器与 `.so` 库**中。第三方宿主即使通过内核拿到 `viper_tape`/`viper_hifi`/`viper_clear` 的链接，用普通音频播放器直接解码也**不会自动获得这些端侧音效处理**；尤其 `-bws` 超清流在设计上依赖端侧模型超分重建。

---

## 二、HiFi 以上音质档位全景表

证据来源：`com/kugou/common/entity/k.smali`（音质枚举，构造器 `<init>(String name, int ordinal, int type, String label)`）、`entity/k.c0(I)Ljava/lang/String;`（type → `/v5/url` 的 `quality` 参数）、`KGMusic` / `j1`（哈希字段与可用性位掩码）、`MusicInfo$DataBean$c` 与 `KGSong`（上游 JSON 键）。

| 业务档位 | 枚举字段 / 枚举常量名 | `type` | `/v5/url` `quality` 字符串 | 官方 label（`k` 内 label） | 本地哈希字段 / getter | 上游 JSON 键（实测字面量） | 资源可用性判定 | `w1` 灰度开关 | `QualityFeeUtils` 播放权益 |
|---|---|---|---|---|---|---|---|---|---|
| 无损音质（基准参照） | `n` / `QUALITY_SUPER`（注意名字带 SUPER，实为 flac） | `3` | `"flac"` | 无损音质 | `sqHash` / `getSqHash()` | **`hash_flac`**（映射到 `setSqHash`） | 哈希非空（回退检查） | — | 默认 tier 0：普通音乐会员 `m_type` 1..4（开关 `listen.switchparam.play_lossless_song_pay_v2` 默认 0） |
| 高品音质（参照） | `j` / `QUALITY_HIGHEST` | `2` | `"320"` | 高品音质 | `hash320` / `getHash320()` | `hash_320` | 哈希非空 | — | 默认 tier 1：直接放行（开关 `listen.switchparam.play_hq_song_pay` 默认 1） |
| **Hi-Res（一档）** | `o` / `QUALITY_HIFI_HIGH` | `4` | `"high"` | Hi-Res音质（面板部分处显示 `Hi-Res`） | `hashHigh` / `getHashHigh()` | `hash_high` | `qualityMap & 0x40`（bit 6，`j1.K`）+ `hashHigh` 非空 | — | 默认 tier 2：`vip_type==6`（灰度 `dl5/h.e(0x7c)` 可切 tier 3 `user_type&16`）；兜底 `D` 不适用 |
| **Hi-Res（二档 super）** | `p` / `QUALITY_HIFI_SUPER` | `5` | `"super"` | **Hi-Res音质**（与 type 4 同 label） | `hashSuper` / `getHashSuper()` | **`hash_super`**（映射到 `setHashSuper`） | 回退检查中仅要求 `hashSuper` 非空 | — | 内核/协议层属高音质，官方 `QualityFeeUtils.L` 列表主要管 `high` 等，`super` 走自身取流权益 |
| 杜比音质 | `q` / `QUALITY_DOLBY` | `6` | `"dolby"` | 杜比音质 | `hashDolby` 等 / `getHashDolby(k)` | `hash_dolby` | `j1.x` 等（含 `qualityMap` 判定） | `w1.z0()` | tier 3：`user_type & 16` |
| 杜比 448K / 1500K | `G0` / `QUALITY_DOLBY2_448K`；`H0` / `QUALITY_DOLBY2_1500K` | `90` / `91` | `"dolby2_448k"` / `"dolby2_1500k"` | 杜比音质448K / 杜比音质1500K | `hashDolby448K` / `hashDolby1500K` | `hash_dolby2_448k` / `hash_dolby2_1500k` | `j1.A(J)` / `j1.x` | `w1.z0()` | tier 3（杜比组 `{6,90,91}`） |
| **蝰蛇全景声** | `r` / `QUALITY_VIPER` | `9` | `"viper_atmos"` | 蝰蛇全景声 | `hashViper` / `getHashViper()` | `hash_viper_atmos` | `qualityMap & 0x8000`（bit 15，`j1.x0`）+ `hashViper` | `w1.U0()` | **tier 3：`user_type & 16`**；`D` 兜底 mask=`4`（`99` 映射为 `9` 共用） |
| **蝰蛇母带** | `B` / `QUALITY_VIPER_MASTERTAPE` | `30` (`0x1e`) | `"viper_tape"` | 蝰蛇母带 | `hashViperMastertape` / `getHashViperMastertape()` | 蛇形 **`hash_viper_tape`**；驼峰 **`hashViperMastertape`**（`KGSong`） | `qualityMap & 0x1000000`（bit 24，`j1.t0`）+ 哈希非空 | `w1.Y0()`（底层 `zi5/f0.o()`） | **tier 3：`user_type & 16`**；`D` 兜底 **mask=`1`（bit 0）** |
| **蝰蛇超清（端侧超清）** | `E` / `QUALITY_VIPER_CLEAR` | `33` (`0x21`) | `"viper_clear"`；省流时 **`"viper_clear2"`** | 蝰蛇超清（面板部分分支显示“端侧超清”） | `hashViperClear`（另有本地 `hashViperClear2` 字段）/ `getHashViperClear()` | `hash_viper_clear`（回退判断用 `hashViperClear`） | `qualityMap & 0x10000000`（bit 28，`j1.l0`）+ `hashViperClear` | 总开关 `w1.S0()`=`listen_switch.vipper_clear.first_show_open`（**默认 0**）；资源开关 `w1.T0()`=`listen.switchparam.viper_clear_enable`（默认 1） | **tier 3：`user_type & 16`**；`D` 兜底 **mask=`2`（bit 1）** |
| **蝰蛇HiFi** | `W` / `QUALITY_VIPER_HIFI` | `53` (`0x35`) | `"viper_hifi"` | 蝰蛇HiFi（部分文案位显示“HiFi音质”） | `hashViperHiFi` / `getHashViperHiFi()` | **驼峰 `hashViperHiFi`**（`KGSong.optString` 实证；未在包内发现蛇形 `hash_viper_hifi` 字面量） | `qualityMap & 0x1000000000000`（**bit 48**，`j1.p0`）+ `hashViperHiFi` | `w1.X0()`（底层 `zi5/f0.m()`） | **tier 3：`user_type & 16`**；**不在 `D` 位掩码兜底内** |
| 索尼 360RA L1/L2/L3 | `f0` / `g0` / `q0` | `72` / `73` / `74` | `"360ra_l1"` / `"360ra_l2"` / `"360ra_l3"` | `360 Reality Audio L1/L2/L3` | `getHashSony360RA(k)`（另有 `hashHearProtect` 对应护耳） | —（单独接口/字段） | `j1.V(k, music)` + 开关 `w1.v0()` | `w1.v0()` | tier 3（`{72,73,74}` 组），走 `audioType=16`（`AudioType_Sony360RA_Audio`） |
| **蝰蛇全景声3.0** | `N0` / `QUALITY_VIPER_ATMOS3` | `99` (`0x63`) | `"viper_atmos3"` | 蝰蛇全景声3.0 | `hashViperAtmos3` / `getHashViperAtmos3()` | 扩展 Map 键 **`"viper_atmos3"`**（`MusicInfo$DataBean$c`）；`KGSong` 中驼峰 **`"hashViperAtmos3"`** | **`qualityBits`（字符串）经 `j1.i0` 位检查**（由 `j1.f0` 调用）+ `hashViperAtmos3` | `w1.R0()`（要求 `U0()`、`Q0()`、`ViperSharedPreference.W()` 与 **`f4.u()` 运行时资源已安装就绪**） | **tier 3：`user_type & 16`**；兜底 `D` 先将 `99` 映射为 `9` → **mask=`4`** |
| 护耳音质 | `r0` / `QUALITY_HEAR_PROTECT` | `75` | `"hearing_protection"` | 护耳音质 | `hashHearProtect` | — | `j1.J(qualityBits)` + `w1.E0()` | `w1.E0()` | tier 3 |

### 关键纠偏与注意事项

- **`type` ID 与枚举 ordinal 不同**：例如 `W`（蝰蛇HiFi）ordinal 是 40，但 **`type=53`**；`E`（超清）ordinal 是 22，但 **`type=33`**。代码里比较 `p2 == k.getType()` 用的是 `type` 值（30/33/53/99），不是 ordinal。
- **`hashSuper`（`hash_super`）≠ `flac`**：回退方法中 `type=5`（`p`，`super`）读取 `getHashSuper()`，而 `type=3`（`n`，`flac`）读取 `getSqHash()`（其来源经 `lq0/d.smali` 实证为上游 **`hash_flac`**）。内核/宿主不能把 `hash_super` 当作无损 `flac` 使用。
- **默认码率表 `fW0` 只是保守展示/估算值**：例如母带(30) 在 `fW0` 表里写的是 320、全景声 1660、超清 3600 等，不能作为实际文件码率承诺（母带真实规格由端侧 VNS 链与文件编码决定）。
- **上游哈希键命名不统一**：`MusicInfo$DataBean$c`（`AudioInfoBean`）用蛇形 `hash_viper_atmos`、`hash_viper_tape`、`hash_viper_clear` 和 Map 键 `viper_atmos3`；而 `KGSong` 的 JSON 序列化/反序列化用驼峰 `hashViperMastertape`、`hashViperHiFi`、`hashViperAtmos3`、`hashViperClear2`。解析上游数据时需要兼容两套命名。

---

## 三、官方回退链与取流协议（`/v5/url`）

### 3.1 官方音质回退（`KGMusic.getNearestSongQualityHash(k)`）

以下结论已核对 `KGMusic$c` 的 `<clinit>` switch 映射表（case 1..18 对应 `q, G0, H0, f0, g0, q0, E, B, W, r0, N0, r, p, o, n, j, i, h`）与方法内原始分支指令：

```text
全景声3.0 N0 (99)
  ├─ 条件：w1.R0() 开启 && j1.f0(qualityBits) 位存在 && hashViperAtmos3 非空 → 返回 hashViperAtmos3
  └─ 否则 → 回退 r (9 全景声)

全景声 r (9)
  ├─ 条件：w1.U0() 开启 && qualityMap bit15 (0x8000) && hashViper 非空 → 返回 hashViper
  └─ 否则 → 回退 p (5 super)   ← 注意：不是直接回退 flac！

超清 E (33) 与 母带 B (30) 共用 pswitch_a（互备逻辑）：
  当 w1.S0()（超清总开关，默认关）为 true 时：
    - 请求 E：若 w1.T0() && bit28 (0x10000000) && hashViperClear 非空 → 返回超清 hash
              否则 → 回退 B (30 母带) 分支
    - 请求 B：若 w1.Y0() && bit24 (0x1000000) && hashViperMastertape 非空 → 返回母带 hash
              否则 → 回退 E (33 超清) 分支（超清分支再检查 T0+bit28+clear hash，若仍不满足 → 落到 W(53)）
  当 w1.S0() 为 false（超清总开关关闭）时：
    - 母带自身条件（Y0 + bit24 + hashMastertape）满足 → 仍可返回母带 hash
    - 否则 → 尝试超清（T0 + bit28 + hashClear）→ 仍不满足则落到 W (53 蝰蛇HiFi)

蝰蛇HiFi W (53)
  ├─ 条件：w1.X0() && bit48 (0x1000000000000) && hashViperHiFi 非空 → 返回 hashViperHiFi
  └─ 否则 → 代码写死回退 k.q0（type 74 = 360 Reality Audio L3）
              随后沿索尼360RA L3(74)→L2(73)→L1(72)→（杜比/全景声/super/high 分支）继续下退

super p (5) → hashSuper 非空返回，否则 → o (4)
Hi-Res o (4) → hashHigh 非空 && bit6 (0x40, j1.K) 返回，否则 → n (3)
flac n (3) → sqHash（hash_flac）非空返回，否则 → j (2)
320 j (2) → hash320 非空返回，否则 → i (1)
标准 i (1) / 流畅 h (0) → hashValue 非空返回，最终兜底 hashValue

护耳 r0 (75) → w1.E0() && j1.J(qualityBits) && hashHearProtect → 护耳 hash；否则 S0() 开则到 E(33)，关则到 B(30)
```

要点：
- 回退不仅看哈希是否非空，还同时检查 **`qualityMap` 位掩码**或 **`qualityBits` 字符串位**以及 **`w1` 灰度开关**。
- `w1.U0()`（全景声基础开关）逻辑为：`zi5/f0.k()` 为真，且不能是“32 位 `armeabi-v7a` 架构且 `listen.switchparam.disable_viper_32` 开启”的设备（默认 `disable_viper_32=true`）。`w1.R0()`（全景声3.0）额外要求本地 **Panoramic 运行时包已就绪（`f4.u()`）**。

### 3.2 `/v5/url` 请求参数（`UrlRequestor`）

| 参数 | 官方行为 | 对内核的说明 |
|---|---|---|
| `hash` | 传入**按目标音质解析后的独立哈希**（先经 `getNearestSongQualityHash` 选哈希写入 `KGFile`/任务，再赋给 `UrlRequestor.b` 作为 `hash` 发出）。请求全景声/母带等不能只拿 128 标准 `hash` 配 `quality=viper_*`。 | 调用方必须先传对档位对应的哈希。 |
| `quality` | `entity/k.c0(type)` 字符串（如 `"viper_tape"`、`"viper_hifi"`、`"viper_atmos3"`）。**特例**：当 `type == 33`（超清）且 `UrlRequestor.D == true` 时，改为传 **`"viper_clear2"`**（`getChargeUrl` 与免费参数组装处均如此）。 | 内核 `song_url.rs` 直接透传 `quality` 字符串，无白名单拦截，已能支持这些值。 |
| `UrlRequestor.D`（`viper_clear2` 开关） | 由 `job/o.T` 传入，`job/o` 构造参数来自 `ji3/g.V()`，而 `ji3/g.t0` 在 `FileManager` 中两处均由 **`KGFile.L2()`** 赋值。`KGFile.L2()` 实证为：**`KGFile.e` 字符串以 `"-bws"` 结尾**（`bws` = BandWidth Saving，带宽节省/省流标记）。 | `viper_clear2` 是超清的**省流带宽变体**请求模式。 |
| 响应扩展名修正 | `job/o.M` 响应处理：当 `quality == E(33)` 且 `T`（`viper_clear2` 模式）为 true 时，强制调用 `B("flac")` 将 `extname` 设为 **`"flac"`**。 | 省流超清在协议层以 FLAC 容器下发，端侧超分后播放。 |
| `usable_quality` | 传**数值型** `type`：`QualityFeeUtils.q(qualityType, true)`（`Hashtable` 中 `Integer`），受 `usableQuality` IPC 开关与 `j1.F0()` 控制。 | 内核目前未传 `usable_quality`。 |
| `cmd` | `UrlRequestor.p(IZ)I`：低音质 `k.h`（type 0）在参数布尔值为 true 时 `cmd=22 (0x16)`，否则 `cmd=21 (0x15)`；**其它所有音质（含 flac/Hi-Res/蝰蛇各档）在 true 分支为 `cmd=26 (0x1a)`，false 分支为 `cmd=25 (0x19)`**。 | 内核固定 `cmd=26`，与官方非低音质常用分支值一致。 |
| `quality_demotion` | 当 `behavior="play"` 且 IPC 开关 `PlayServerDegrade` 开启时，附加 `quality_demotion="1"`（服务端音质降级协商）。 | 内核未传，可按需 opt-in。 |
| 客户端身份 | 标准版 `appid=1005`、`clientver/version=20489`、`pid=2`、`page_id=151369488`、`pidversion=3001`；付费链 key 使用 `MD5(hash + salt(57ae...) + appid + mid + userid)`。 | 阶段 2 已在内核对齐 `version/clientver=20489` 与身份参数。 |

---

## 四、会员与资产权益矩阵（`QualityFeeUtils`）

证据：`smali_classes20/com/kugou/framework/musicfees/utils/QualityFeeUtils.smali`（`B(I)` 播放权限、`z(I)` 下载权限、`L(I)` 需会员音质集合、`n(I)` 权益层级、`D(II)` 资产兜底）、`smali_classes28/vh3/a.smali`（账号 VIP 状态）、`smali_classes22/com/kugou/common/useraccount/entity/SVIPAssetsExtInfo.smali`。

### 4.1 基础资格判定 `QualityFeeUtils.B(quality, mode)`

1. 不在需会员音质集合 `L(quality)` 内的 → 直接 `true`（如 128 标准音质）。
2. 未登录（`!G2()`，`G2()` 即 `userid > 0`）且非特定 320 免费灰度 → `false`。
3. 按 `tier = n(quality)` 判定：
   - `tier 0` → `M2()`：音乐会员类型 `m_type`（持久化 `user_music_type`）在 1..4（无损 `flac` 默认走这里）。
   - `tier 1` → 直接 `true`（320 高品音质默认走这里）。
   - `tier 2` → `J()` 即 `vh3/a.k3()`：**`vip_type == 6`**（超级 VIP 类型码；`high` 默认走这里，灰度 `dl5/h.e(0x7c)` 可切到 tier 3）。
   - `tier 3` → `j3()`：**`user_type & 16 != 0`**（`getVipUserType()` 的第 16 位，超级会员 SVIP 位；`viper_atmos`/`viper_tape`/`viper_clear`/`viper_hifi`、杜比、索尼360、护耳默认全在 tier 3）。

### 4.2 资产权益包兜底 `D(quality, p1)`（已购资产/音色权益包放行）

当主判定未通过时走 `D` 兜底，条件链：

- 先将 **`99`（全景声3.0）映射为 `9`（全景声）**；
- 部分免费/已购路径直接放行（`y(quality)`、`gr3/m0.U()`、`hf/k` 已购音质列表、`zi5/z.n0(quality)` 等，受各自开关门控）；
- 资产位掩码路径（受配置开关 `q1.C2()` 门控，且须 **`vip_type == 6`（`vh3/a.k3()`）** 且 `gr3/m0.D()` 非空）：
  - 读取 `SVIPAssetsExtInfo.e()`，该方法返回内部字段 `d`，其 JSON 来源精确为 **`user_right_type`**（`optInt("user_right_type", 0)`）；
  - 所属对象 JSON 根键为 **`vip_assets_expand_info`**（`SVIPAssetsExtInfo` 还包含 `user_right_list` 数组：`type`/`asset_id`/`begin_time`/`end_time`/`valid`，以及 `tone_packet` 音色包、`ring_info` 等）。

| 音质（兜底映射后） | `user_right_type` 位掩码 | 位号 |
|---|---|---|
| 蝰蛇母带（30） | `1` | bit 0 |
| 蝰蛇超清（33） | `2` | bit 1 |
| 蝰蛇全景声（9，**含全景声3.0 `99` 映射**） | `4` | bit 2 |
| 蝰蛇HiFi（53） | **不支持此掩码兜底** | — |

下载权限 `z(quality)` 结构类似，但 `n` 换为 `i(quality)` 层级映射，且给 `D` 传 `p1=1`。

与阶段 2 内核会员接口的关系：`/user/vip/detail` Standard V3（`/vipos/v1/vip_info/detail/query`）已保留原始响应字段，宿主可通过 `user_type & 16`、`vip_type` 及（若上游下发）`vip_assets_expand_info.user_right_type` 精确复现上述判定，而不必仅靠 `membership_summary.member_type` 二分。

---

## 五、蝰蛇音效与音质的核心播放逻辑（端侧 DSP 深拆）

### 5.1 两条正交概念：蝰蛇“音质” vs 蝰蛇“音效”

- **蝰蛇音质档位**：曲库服务端提供的特定编码/制作资源（独立 `hash_*`），通过 `/v5/url` 下载或流式拉取。例如母带是特殊制作/编码的音源文件，超清省流版是配合端侧超分的压缩流。
- **蝰蛇音效（音效市场）**：用户手动选择的均衡器/脉冲响应/空间声场预设，例如 `VIPERIREffect`（IR 脉冲响应）、`Viper4androidEffect`（Viper4Android 音效）、`HAViper2SoundEffect`（走 `ViPERCreativeCore` tag `0x63636976` 的音效实例）、`VinylEngineEffect`（黑胶）、`ViperIsolateEffect`（人声隔离）、`ViperAREffect`（空间音箱摆位增强）、`DtsEffect` 等。它们对应 `app/eq/...` 与音效市场协议，与选哪个音质档位独立，但共享同一原生效果链。

所有原生效果挂在 **`KGCoreEffectController`（`an3/c`）** 的固定 **36 槽位 `AudioEffect[]`** 链上（`k()` 返回顺序即处理链顺序），`i0(effectType, extra, enable, enableExtra)` 负责按效果实例 `setEnabled`（部分类型走专用开关方法，如 `ViPERAtomsSurroundEffect` 用 `P0`，`VipermcsEffect` 直接 `setEnabled`；开启 `DtsEffect` 或 `VipermcsEffect` 后还会额外调 `s0(p1)` 处理互斥）。

`k()` 完整 36 槽顺序（括号内为原生 tag / 引擎备注）：

```text
 0 AutomixEffect                1 RtReMixerEffect            2 VolumeBoostEffect
 3 IIREqualizer                 4 IIREqualizer10             5 SurroundAndVolume
 6 BassEffect                   7 BassBoostEffect            8 VIPERIREffect（IR 音效）
 9 Viper4androidEffect（libviper4android.so）  10 VIPER3DEffect   11 Virtualizer
12 ViPERAtomsSurroundEffect（全景声环绕）      13 VinylEngineEffect  14 ViperIsolateEffect
15 ViperAREffect（音箱摆位/空间增强）          16 ViPERCreativeCoreEffect（tag 0x63636976，libvipercreativecore.so）
17 SurroundEffect               18 StretchEffect              19 VipermcsEffect（tag 0x73636d76，libvipermcs.so）
20 ViPERMultichannelUpmixEffect（tag 0x78756d76，libviperupmix.so）  21 DtsEffect（tag 0x64747330）
22 AlphaWaveEffect              23 VDEEffect（蝰蛇设备增强）   24 VSEnEffect
25 SuperResolutionEffect（超分辨率神经网络模型节点）           26 DRLEffect（tag 0x64726c65，DRL/LUFS）
27 LoudnessBoostEffect          28 HearingCalibStageEffect     29 HearingCalibEffect
30 VolumeEffect                 31 ChannelSwap                 32 ViperHDEffect
33 CarAudioEnhanceEffect        34 ThreeDLiyinPlusEffect       35 BrainwaveHealingEffect
```

原生工厂 `EffectInstanceCreator` 按 `effectType`（四字符 ASCII 整数 tag）创建实例，`instance(I[B)` 按 `KGSO` 分支返回不同原生接口：内建（`libkugouplayer`）、Viper4Android、Viper MCS、动态 Upmix、Dolby SDK / V2、ViPERCreativeCore、DTS、Panoramic 3.0 SDK。

### 5.2 加载入口分流：`KGPlayerManager.S3(AudioTypeInfo info, int songQuality, boolean p3, String filePath)`

该方法在 `W9` / `M9` / `q4` 等真实加载数据源流程（`realLoadDataSource`）中被调用。参数 `p3` 由调用方传入 **`KGFile.L2()`**（日志标签明写 `file.isBandWidthSaving`，即文件标识 `-bws` 省流标记）。全文指令逻辑如下：

```text
1. 入口复位：若 O3(0x64726c65 /* DRLEffect */, null, null) 为 true：
     打日志 "重置蝰蛇HiFi..., 关闭音效"（及 check_lufs 的 setEffectEnable false）
     调 cc(0x64726c65, null, false, null) 关闭 DRL 效果器。

2. songQuality == 30 (k.B 蝰蛇母带)：
     打日志 "播放母带..."
     info.setViperNaturalSoundEnable(true)   → 只设置 AudioTypeInfo 的 VNS 标志与采样率，结束。

3. songQuality == 53 (k.W 蝰蛇HiFi)：
     isCacheFile = (TextUtils.isEmpty(filePath) || FileUtil.s1(filePath))
     打日志 "播放蝰蛇HiFi isCacheFile=..., filePath=..."
     仅当 isCacheFile == true：
        打日志 "播放蝰蛇HiFi..., 打开音效"
        cc(0x64726c65, null, true, null)     → 开启 DRLEffect，结束。

4. songQuality == 33 (k.E 蝰蛇超清)：
     若 p3（file.isBandWidthSaving）为 true：
        isCacheFile 同上计算；若 isCacheFile == true：
           打日志 "播放蝰蛇超清..., 打开模型和音效"
           info.setSRFlag(1, 96000, 3)                 // srflag=1, samplerate=96000, sampleformat=3
           cd(96000, 4, QualitySaveModelHelper.t(), "") // setSREffectParam(96000, modelType=4, modelPath, "")
           dd(0.7, 3)                                  // setSRFEffectDowngradeParam(maxrtf=0.7, count=3)
     若 p3 为 false（或缓存未就绪）：
        仅打日志 "播放蝰蛇超清 songQuality=..., file.isBandWidthSaving=..."，不在 S3 中加载模型。

5. 其它音质 → 直接返回（走普通 DSP 音效设置流程）。
```

**为什么强调 `isCacheFile`？**
`FileUtil.s1(path)` 实证为：路径包含 **`"/tp2p/"`** 或 **`"/tpp/"`**（酷狗 P2P/边下边播缓存目录），或后缀属于 **`['.kgtmp', '.kgt', '.kge', '.mgg', '.mflac']`**（临时/加密缓存格式）。也就是说：

- 纯 HTTP 网络直链流（非缓存文件）播放时，蝰蛇HiFi 的 DRL 与超清的 SR 模型**不会立即在 `S3` 打开**（避免对不可随机定位的网络裸流做强状态/神经网络处理）；
- 进入边下边播缓存（`/tp2p/`、`/tpp/` 或 `.kgtmp` 等）或本地文件就绪后，这两个端侧处理才开启。文件预加载/渲染任务 `filemanager/job/c` 中也印证了这一点（见下）。

### 5.3 蝰蛇母带（30, `viper_tape`）播放机制

1. **VNS 采样率与硬件探测（`AudioTypeInfo.setViperNaturalSoundEnable(true)` 原文）**：
   - 先调用 `AudioTrack.getMinBufferSize(192000, 12, 2)`（192kHz、`CHANNEL_OUT_STEREO=12`、16bit PCM=2）：
     - 返回值 `> 0` → 设置 `flagViperNaturalSoundOpen_ = 1`、`vnsSampleRate_ = 192000`，返回 `true`。
   - 若 192kHz 不支持：尝试 `getMinBufferSize(96000, 12, 2)`，同时上报统计埋点 **`"ViperNotSupport192K"`**（携带 96k 探测结果）。若 `> 0` → `vnsSampleRate_ = 96000`，返回 `true`。
   - 两者都不支持 → `flagViperNaturalSoundOpen_ = 0`、`vnsSampleRate_ = -1`（`ViPERNaturalSoundSampleRate_INVALID`），返回 `false`。
2. **播放格式与 FX 策略**：
   - `playFormat = 1`（常量名实证 **`AudioPlayFormat_Float32`**；`AudioPlayFormat_SignedInt16=0`、`Auto=-1000`）：在 `PlaybackFeedbackPcmManager` 母带模式（mode 1）和离线文件渲染任务 `filemanager/job/c$a` 中均显式 `setPlayFormat(1)`。
   - `masterFxPolicy_` 默认读取配置 **`listen.switchparam.master_fx_policy`**，默认值 **`0x12`（18 = `MASTER_FX_DEFAULT_POLICY`）** = `POST_LIMITER(0x10) | FFMPEG_48K_HF(2)`。其它策略位：`LEGACY_192K=0`、`FFMPEG_48K=1`、`POST_LIMITER=0x10`、`AUTO_FALLBACK=0x20`、`PERF_TRACE=0x40`。
   - 原生链路关联 Viper Natural Sound / `ViPERCreativeCore`（`libvipercreativecore.so`，JNI `com.kugou.common.player.kugouplayer.ViPERCreativeCore.nativeGetInterface`，硬件浮点 FTZ 开关 `listen.switchparam.viper_creativecore_ftz` 默认开启=1）。`S3` 先关掉 DRL，正是为了不让动态范围限制器压缩母带的动态范围。
3. **离线 WAV 渲染（`filemanager/job/c$a`）**：
   - 创建一个 `AudioTypeInfo`，执行 `setSaveToWavFile(目标路径, 1)`（`SaveToWavFileType_WAV=1`，另有 FLAC=2）、`setViperNaturalSoundEnable(true)`、`setPlayFormat(Float32)`、`sleepMsPerSecond(100)`（限速保护 CPU），通过 `manager/q.n` 交给播放器内核跑离线渲染输出 WAV。`job/c$c` 对应处理蝰蛇HiFi 类渲染并在渲染前设置 DRL（`0x64726c65`）。
4. **PCM 反馈/能力预检（`PlaybackFeedbackPcmManager`，日志 tag `JamesPcmFeedback`）**：
   - 辅助映射 `helper/r.a(quality)`：`30 → mode 1`、`53 → mode 2`、`33 → mode 3`、其它 → `0`。
   - mode 1（母带）调内部方法 `q`/`s`：尝试 `setViperNaturalSoundEnable(true)` 且 `setPlayFormat(1)`，若抛异常或返回 false 则恢复关闭并回调 **`"mastertape_not_supported"`**（向上层报告当前设备不支持母带原生链）。
5. **无缝切音质与倍速限制**：
   - `kgplayer/b.T1`（日志 `updatePlayerAudioTypeInfoParam`）：无缝切换前后只要任一方是母带(30)，就根据新旧 `vnsSampleRate` 是否 `> 0` 重新计算 `setViperNaturalSoundEnable`；全景声 `r`(9)、Hi-Res `o`(4)/`p`(5) 之间切换时 `playFormat` 取两者最大值平滑过渡。
   - 倍速/变调：默认不支持。`PlaybackServiceUtil.songQualitySupportSpeedAndPitch` 通过 **SkyLadder 设备性能分级平台**读取 `("music_play", "viper_mastertape_support_speed_and_pitch")`，只有下发值 `> 0`（性能达标设备）才允许母带开倍速/变调。

### 5.4 蝰蛇HiFi（53, `viper_hifi`）播放机制

- **端侧核心音效节点是 `DRLEffect`（`EFFECT_DRLEffect = 0x64726c65`）**：一个动态范围限制（Dynamic Range Limiting）/响度控制节点，位于效果链索引 26。开启方式是 `an3/c.i0` → `DRLEffect.setEnabled(true)`。
- 与 `W9` 输出通道配合：`PlaybackServiceUtil.B6(wrapper)` 专门判定 `songQuality == k.W.getType()`（即 53）。在 `KGPlayerManager.W9` 中，当 `c7(wrapper)`（`o` 4 或 `p` 5，即 Hi-Res/super）**或 `B6(wrapper)`（蝰蛇HiFi 53）**成立时：
  - `info.setPlayFormat(1)`（**Float32 浮点输出**）；
  - `info.audioType = 5`（写入 `AudioTypeInfo.audioType`，非默认 0；常量表中 5 名字为 `AudioType_KUQUN_MUSIC`，此处复用该通道配置高规格输出）。
- **DRL 参数说明**：`AudioTypeInfo` 提供 `setDrlLufs(float)`（内部乘 `1000.0f` 转成整型毫 LUFS 存入 `drlLufs_`）和控制器 `setDRLLufs`（`KGPlayerManager.Qb` → `an3/c.c0`）。静态代码中 `setDRLLufs` 的明确业务调用方是 `zi/f0`（`MvSoundEffectManager setupMvLufsIfNeed`），那是 **MV 播放的 LUFS 响度均衡**（`MV.v1()==1` 时开 DRL + `Zb(true)` 开 Limiter + `Qb(MV.x3()/1000.0f)`），不要与蝰蛇HiFi 混淆。蝰蛇HiFi 在 `S3` 与 `PlaybackFeedbackPcmManager` mode 2 中只开启 DRL 节点，未写入专属 LUFS 浮点值，其具体目标响度/Limiter 参数使用原生节点内部默认或运行时参数。
- 与离线任务配合：`filemanager/job/c$c` 在启动播放器渲染任务前对 `an3/c` 调用 `i0(0x64726c65, null, p3, null)` 设置 DRL 开关。

### 5.5 蝰蛇超清（33, `viper_clear` / `viper_clear2`）端侧超分机制

蝰蛇超清是 **“端侧 AI 超分辨率（Super Resolution）音质重建”** 方案，界面部分文案直接叫 **“端侧超清”**。它把上传/传输环节的流做成更省带宽的形式，在播放设备上用神经网络模型重建高频到 **96kHz**：

1. **模型参数注入**：
   - `info.setSRFlag(1, 96000, 3)`：直接写入三个原生字段 `srflag=1`（`SUPER_RESOLUTION_HD_FLAG`）、`samplerate=96000`（`SUPER_RESOLUTION_HD_SAMPLERATE`）、`sampleformat=3`（`SUPER_RESOLUTION_HD_FORMAT`）。
   - `cd(96000, 4, modelPath, "")`（`setSREffectParam`）→ `an3/c.x0` → `w0(0, 96000, 4, modelPath, "")`：将采样率 96000、`modelType=4` 和模型文件路径交给 `SuperResolutionEffect` 原生节点。
2. **算力保护（RTF 降级）**：`dd(0.7, 3)`（`setSRFEffectDowngradeParam`）设置 **`maxrtf=0.7`**（实时率阈值，推理耗时/音频时长）与 **`count=3`**，模型推理性能跟不上时自动降级，避免播放卡顿。
3. **模型下发与校验（`com.kugou.android.app.eq.songquality.res.QualitySaveModelHelper`）**：
   - 读取配置键 **`listen_otherparam_quality_save_mode_url_info`**（Gson 解析为 `Map<String, ModelConfig>`，`ModelConfig` 含 `url`、`name`、`md5` 三个字段；另有 `auto_download`、`max_try` 配置项控制自动预下载）。
   - **内置默认 JSON** 按平台键 `9400` 与 `9500` 区分（代码用 `hj/h.o()` 选 `9500`、`hj/h.m()` 选 `9400`，模型文件名也带 `_9400` / `_9500` 后缀——命名形态为天玑 Dimensity 9400 / 9500 平台定向优化包；`hj/h` 的具体系统属性判断未逐行展开，此处标注为合理推断）：

     | 平台键 | 默认下载 URL（zip） | 解压后模型文件名（`name`） | 内置 MD5 |
     |---|---|---|---|
     | `"9500"` | `https://webfile.yun.kugou.com/8db180e1d83dc356b6712e731aff8512.zip` | `srnet_mbv3_96khz_fast_hop512_341ms_9500.dla` | `d699da2c9b22cc9faa57b3ae8ea324c6` |
     | `"9400"` | `https://webfile.yun.kugou.com/a1bc5ab39c5812c0a0222577a55c7639.zip` | `srnet_mbv3_96khz_fast_hop512_341ms_9400.dla` | `1faa948e1f42cfe9a7261151f3554dfd` |

     模型名直接揭示了网络结构参数：**SRNet、MBV3（MobileNetV3）骨干、96kHz 输出、hop_size=512、感受野/窗长 341ms**，扩展名 `.dla`。
   - **下载与实机校验**：通过 `ResDownloader` 下载 zip 到资源目录 → 解压目标文件 → 校验文件 MD5 → 调 `D(modelPath, callback)` 执行**实机模型加载/测试推理校验**（日志 `[testModel]校验模型开始`）。只有文件有效且测试通过才回调 `onSuccess(modelPath)`，此后 `QualitySaveModelHelper.t()` 才会返回该 `.dla` 文件的绝对路径供 `S3` 的 `cd(...)` 使用；否则返回 `null`。
4. **普通超清 vs `viper_clear2`（省流超清）**：
   - 普通超清（`KGFile.L2()` false，不带 `-bws`）：`S3` 不加载 SR 模型，按普通超清流播放；
   - 省流超清（`-bws`，`L2()` true）：请求 `quality=viper_clear2`、响应容器名置为 `flac`，播放缓存就绪时加载上述 SR 模型超分重建。客户端还有 `listen_otherparam_quality_model_test` 等配置与模型测试流程用于设备兼容性筛选。

### 5.6 蝰蛇全景声（9）与全景声3.0（99）播放机制

#### A. 全景声（9, `viper_atmos`）与多声道 DSP

- 资源来自 `hashViper`（上游 `hash_viper_atmos`），是多声道/全景声编码音源。
- 效果链上有专门的 `ViPERAtomsSurroundEffect`（槽位 12，通过 `an3/c.P0` 开关）；多声道环绕/渲染引擎 `libvipermcs.so`（`VipermcsEffect` tag `0x73636d76`）支持 5.1/7.1 乃至 5.1.2/7.1.4 等布局符号（`.so` 中可见 `VMCS_x5p1p2`、`VMCS_x7p1p4` 等导出符号）。
- 立体声/非原生多声道音源可借助**上混（Upmix）动态库 `libviperupmix.so`**（`ViPERMultichannelUpmixEffect` tag `0x78756d76`，由 `KGSpatialAudioManager` 控制）上混成多声道。`ViperUpmixSoLoader` 机制：
  - 配置下发 `version`、`url`、`zipMd5`、`soMd5`（均校验 32 位小写 hex 正则），按 ABI（`arm64-v8a`/`armeabi-v7a`）下载 zip 安装；
  - 加载时先 `System.loadLibrary("c++_shared")` 依赖再加载 `libviperupmix.so`；
  - **生效时机明确是 `applies=next_player_creation restartPlayback=false`**：下次创建播放器实例才生效，**不中断当前播放重启**；加载失败延迟到下一进程重试（60 秒失败退避）。

#### B. 全景声3.0（99, `viper_atmos3`）多流渲染链路

1. **原生播放模式（`AudioTypeInfo.setPanoramic3p0`）**：
   - 设置 `flagMultiTrackToMultiChannel = 4`（官方常量 **`MTTC_PANORAMIC3P0`**；其它 `MTTC_*`：0=关、1=OpenAL、2=AudioSuite、3=AudioVivid），`isPanoramic3p0()` 返回 true；
   - **设置 `audioType = 0x0f`（15 = `AudioType_Multi_Stream_Audio` 多流音频解码）**，并保存 `panoramicXmlPath`（渲染 XML）与可选的 `panoramicSectionJsonPath`（分段配置 JSON）。
2. **声道布局 XML 选择（`app/player/utils/g2.d`）**：
   - 资源运行时提供 4 套 XML 文件（`f4$f` 字段与 getter 实证）：`stereoXml`（立体声）、`xml51`、`xml71`、`xml714`。
   - 轨道模式常量名官方写死：**`PANO_TRACK_MODE_5_1 = 0`、`PANO_TRACK_MODE_7_1 = 3`、`PANO_TRACK_MODE_7_1_4 = 5`**：
     - 不满足多声道条件（`p2 == false`）→ 使用 `stereoXml`，`panoramicMultichannel=0`；
     - 多声道开启 → `panoramicMultichannel=1`，`trackMode=0` 选 `xml51`、`trackMode=3` 选 `xml71`、`trackMode=5` 选 `xml714`（不支持的模式拒绝并打 `configure_skipped unsupported_track_mode=`）。
   - 配置成功后 `g4.c(info)` 补充运行时参数。
3. **调用点 `KGSpatialAudioManager.n(...)`**：
   - 从 `HonorAudioClient`（荣耀音频协同客户端）读取设备声道/空间音频能力等级 `r(wrapper)`（等级 `< 6` 视为不支持多声道直传或需系统空间音频处理）；
   - 等级 `< 8` 用 `trackMode=0`（5.1），`>= 8` 用 `trackMode=3`（7.1），`>= 12` 用 `trackMode=5`（7.1.4）；
   - `g2.d` 成功后且等级 `>= 6` 时，设置 **`info.samplerate = 0xbb80`（48000 Hz）**。
   - 注：`KGSpatialAudioManager` 中另有一大块处理华为/荣耀**系统级空间音频开关**（`listen.switchparam.huawei_spatial_audio`、`listen_switchparam_huawei_spatial_audio` 与 `listen.switchparam.spatial_audio`），与蝰蛇自研 DSP 并存并做设备协同。
4. **Panoramic 3.0 SDK 与数据资源动态下发（`app/player/utils/f4` / `f4$f`）**：
   - 包内容：`libpanoramic3p0.so`（按 ABI 从 `so.variants` 选择，`arm64-v8a`/`armeabi-v7a`）、`data` 资源包（内含 XML 组与 `pano_data.bin`，还预置车载/合作定制 XML 如 `panoramic-71-HonorCarLink-HorizonGX7.xml`、`panoramic-714-HonorCarLink-HorizonGX7.xml` 等）。
   - 云端获取：通过资源接口（日志 `query_url responseSuccess=`，资源标识 `viper_atmos3_runtime` / `viper_atmos3_runtime_so`，业务目录 `pano/runtime`）查询下载地址与 MD5（配置含 `version`、`zipMd5`、`zipFileName` 等）。
   - 原子安装与回滚：维护 `installed.json` 与 `installed.json.bak`（带备份恢复、MD5/长度校验 `lengths`），安装目录为 `viper_atmos3_runtime`。
5. **加载与安全回退（`ViperAtmos3SoLoader`，TAG `Panoramic3p0So`）**：
   - 首次使用前确保资源已下载；`EffectInstanceCreator` 遇到 `0x70337030`（`'p3p0'`）触发 `ViperAtmos3SoLoader.loadPanoramic3p0()`，加载 `libpanoramic3p0.so` 后获取 `Panoramic3P0Intf.getInterface([B)`。
   - 失败保护齐全：`Panoramic runtime is not installed`、`Panoramic SDK load failed`、`Panoramic SDK verification failed`（SDK 自检不通过）都会记录日志并 **`Panoramic SDK load failed; retry in next process`（下一进程重试）**，绝不让当次播放崩溃；`g2` 调 `PlayController.setPanoramicDataFiles(...)` 注入数据文件。
   - 与选音质回退联动：`w1.R0()`（全景声3.0 可用性开关）本身就要求 `f4.u()`（运行时资源已安装就绪）为 true，因此运行时缺失的设备在选音质阶段就会沿 `99 → 9` 回退到普通蝰蛇全景声。

### 5.7 杜比、索尼 360RA 与 USB 独占 / DSD 高保真输出

- **杜比（6/90/91）**：软解路径 `KGPlayerManager` 打日志 `"play dolby softDecode set AudioType_Dolby_Audio"` 并设 **`audioType = 17`（`AudioType_Dolby_Audio`）**，杜比 SDK 由 `DolbySdk.getInterface()` / `DolbySdkV2.getInterface()` 提供（`dolbyRequiresV2` 控制代际）。
- **索尼 360RA（72/73/74）**：`Sony360RA.smali` 设置 **`audioType = 16`（`AudioType_Sony360RA_Audio`）**。
- **USB 独占声卡与 DSD（`h1.smali` + `UsbSoundCardController`）**：
  - 开启独占 USB 输出时设置 **`playtype = 1002`（`PLAY_TYPE_HW_USBAUDIO`）**，普通 PCM USB 独占设 **`audioType = 1`（`AudioType_HIFI`）**。
  - DSD 模式（设置页 `DSDSettingFragment`，持久化偏好键 `DSD_OUTPUT_MODE`、`DSD_OUTPUT_FIXED_SAMPLE_RATE`）传入模式 `v0`：
    - `v0 == 1`（Native 直出）：若 `UsbSoundCardController.isSupportNative()` 为 true → `audioType = 29`（`AudioType_DSD_NATIVE`），否则回退 `audioType = 1`；
    - `v0 == 2`（DoP）：若 `UsbSoundCardController.isSupportDoP()` 为 true → `audioType = 30`（`AudioType_DSD_DOP`），否则回退 `audioType = 1`；
    - 另有 `AudioType_DSD_PCM = 31` 模式常量；`ISO`（SACD 镜像）对应 `audioType` 26/27/28。
  - 底层通过 `libkugouhwusbjni.so`（`libusb1.0.so`）与 USB 声卡硬件通信。`DSDSettingFragment` 内嵌链接跳转 **`https://m3ws.kugou.com/hifiVip/download.html?kugouduzhanusb`**（酷狗独占 USB / HiFi VIP 相关页面），说明独占 USB / DSD 是酷狗 HiFi 硬件会员场景的一部分。
  - 注意：USB 独占/DSD 处理的是**本地高解析音源到声卡的输出方式**，与在线蝰蛇流编码规格正交；原生效果链在 USB 独占直出时通常绕过（如 `h1` 中特定比较分支直接 `audioType=1` 复位）。

---

## 六、对照 Rust 内核（`kugou-api-core`）现状与差距落地

> **更新状态（2026-12-26 第二次迭代）**：用户已下达“依据分析改动升级rust业务”指令，下列 P1/P2 项**已在 Rust 内核落地实现并跑通全量 `cargo test`（0 失败）**。原有保守默认行为刻意保留以向后兼容（`QUALITIES` 9 档下标数组、默认 `fallback_chain`、默认不发送 `usable_quality`/`quality_demotion`、`membership_summary` 严格 6 字段、Lite 不注入 `quality_rights`）。以下记录差距与对应的**已落地实现**。

### 6.1 现状中已经对齐的部分

- `/song/url` 请求 `/v5/url` 的 `quality` 参数是**字符串透传**（`q_str(q, "quality", "128")`），没有枚举白名单拦截，所以调用方显式传 `viper_hifi`、`viper_atmos3`、`viper_clear2` 都能正常发往上游。
- `/song/url` 固定 `cmd=26`，与官方 `UrlRequestor.p` 非低音质分支的 `26` 一致；标准版 `pid=2`、`page_id=151369488`、`pidversion=3001`、取流 `version/clientver=20489` 已在阶段 2 对齐官方身份。

### 6.2 差距与建议修改清单（按优先级排序）

| 优先级 | 原差距 | 官方实证依据 | 已落地实现（当前代码） |
|---|---|---|---|
| P1 | **`quality.rs` 未定义 `viper_hifi` 与 `viper_atmos3` 两个档位 code**，`normalize_code` 也不识别 `viper_hifi`/`viper_atmos3`/`viper_clear2` | `entity/k.W` type=53 `quality="viper_hifi"`；`k.N0` type=99 `quality="viper_atmos3"` | **已落地**：`SPECS` 扩至 11 档（新增 `viper_hifi` label `蝰蛇HiFi`、`viper_atmos3` label `蝰蛇全景声3.0`，均 `downloadable=false` 仅诊断）；`normalize_code` 支持两者及 `viper_clear2`（归一家族 `viper_clear`）。`/song/url` 的 `quality` 参数层本就字符串原样透传，`viper_clear2` 可直接发往上游。 |
| P1 | **各档 label 与官方口径不一致**：`super` 原为 `"Super"`、`320` 原为 `"高音质"` | `entity/k` `<clinit>`：`p`/`o` label 同为 `Hi-Res音质`、`j` label=`高品音质` | **已落地**：`320` label 改为 `高品音质`，`super` label 改为 `Hi-Res(super)`；`QualitySpec` 新增 `type_id`（官方 `entity/k.getType()` 值）并在 `quality_info` 与 `quality_capabilities.options` 中输出 `type_id`。 |
| P1 | **回退未按歌曲真实哈希可用性裁剪，也未提供官方资源回退口径** | `KGMusic.getNearestSongQualityHash`：`99→9→5`，`33↔30` 互备后到 `53` | **已落地**：新增 `official_fallback_chain`（官方静态回退链，无环去重；53 后的 360RA L3 外部档折叠到常规阶梯并在注释说明）与 `official_quality_candidates(song, requested)`（按官方顺序过滤出确有独立哈希的 `(code, hash)`）。默认 `fallback_chain` 保持原保守行为，避免改变 `/song/url/new` 既有对齐结果。 |
| P2 | **哈希键提取若只认蛇形会漏 `viper_hifi`/`viper_atmos3`；易混淆 `hash_super` 与 `hash_flac`** | `KGSong` 驼峰 `hashViperHiFi` 等；`sqHash`=`hash_flac`、`hashSuper`=`hash_super` | **已落地**：`quality_hash_keys` 与 `extract_quality_hash` 同时映射蛇形与驼峰键（`viper_atmos3` 额外支持扩展 Map 键 `viper_atmos3`），`flac` 只映射 `hash_flac`/`sqHash`/`sqhash`，绝不使用 `hash_super`，也不拿普通 `hash` 冒充特殊档。 |
| P2 | **`/song/url` 未透传 `usable_quality` 与 `quality_demotion`** | `UrlRequestor` 数值型 `usable_quality` 与 `quality_demotion="1"` | **已落地**：`/song/url` 支持 opt-in 参数 `usable_quality`（显式数值优先）或 `usable_quality_auto=1`（按 `quality_type_id` 自动填 53/99/33/30/9 等）及 `quality_demotion=1`（发字符串 `"1"`，且 `"0"` 不会被 JS truthy 误判为开启）。默认均不发。另抽出 `build_song_url_options` / `apply_song_url_response` 供复用和测试。 |
| P2 | **权益诊断未利用 `user_right_type` 与官方 tier 矩阵** | `QualityFeeUtils.B` tier 3 看 `user_type&16`；`D` 在 `vip_type==6` 下认掩码 1/2/4（bit0/bit1/bit2），53 无兜底 | **已落地**：`quality::vip_quality_rights` 纯函数实现完整矩阵；Standard `/user/vip/detail` 在 `data` 平级注入 `quality_rights`（跨主/后备/`vipinfo` 查找 `vip_assets_expand_info`，兼容 JSON 字符串），`membership_summary` 严格保持 6 字段、Lite 不注入。`/privilege/lite` 上游 `qualities` 补传 `viper_hifi`/`viper_atmos3`，`quality_capabilities.options` 输出 `type_id`/`default_listen_gate`/`requires_client_dsp`。 |
| 提示 | **`stamp_quality` 用容器/码率推断，不能盲信上游回显 `quality`** | `viper_clear2` 响应容器名被官方置为 `flac`，但仍需端侧 SR 超分 | **已落地**：`quality_info` 新增 `requires_client_dsp`（`viper_tape`/`viper_atmos`/`viper_atmos3`/`viper_clear`/`viper_hifi` 为 true）与 `type_id`；`viper_clear2` 的 `quality_info.requested` 保留精确原串，`code` 仍只写证据支持的推断结果，不虚标。 |

### 6.3 给宿主（md3Music 等）集成方的关键提醒

1. **拿到链接 ≠ 复现官方蝰蛇听感**：
   - `viper_tape` 母带在官方端依赖 **192k/96k VNS 原生 DSP 链**和关闭 DRL 的动态保护；
   - `viper_hifi` 在官方端开启 **DRL（动态范围限制/响度处理）**；
   - `viper_clear`（尤其 `viper_clear2` 省流变体）依赖 **端侧 SR 神经网络模型超分到 96kHz**；
   - `viper_atmos3` 是 **Multi-Stream 多流编码**，官方用 `libpanoramic3p0.so` 多流渲染器配合 `pano_data.bin` 播放。
   若宿主使用常规第三方解码器（如系统 MediaPlayer/ExoPlayer、FFmpeg、Symphonia 直接解码），播出来的只是原始码流本身，**不带上述 DSP 效果**；对 `viper_atmos3` 这类多流封装或 `-bws` 省流超清流，普通播放器甚至可能无法正常解码或只能听到未经超分的低解析底流。在未实测确认流编码兼容性前，建议默认向普通用户展示并请求 `flac`/`high` 等传统标准编码档位，把蝰蛇特殊档位作为实验性/诊断能力暴露。
2. **权益判断请用原始字段组合，不要只看 `member_type`**：
   - 蝰蛇/杜比/360RA 看 `user_type & 16`（超会位）；
   - `flac` 看音乐会员 `m_type`/`user_music_type`；
   - 资产包用户额外看 `vip_type==6` 时的 `vip_assets_expand_info.user_right_type` 位（1/2/4）。

---

## 七、关键证据文件索引（均在 Player V22 反编译目录）

| 主题 | smali 路径 / 类名 | 关键方法或字段 |
|---|---|---|
| 音质枚举、`type`、`quality` 字符串 | `com/kugou/common/entity/k.smali` | `<clinit>`、`c0(I)` |
| 音质分组（杜比/索尼360/全景声） | `com/kugou/common/entity/i.smali` | `h`/`i`/`j` 组与 `k.D/Q/W` |
| 哈希字段与回退链 | `smali_classes9/com/kugou/android/common/entity/KGMusic.smali` 与同包 `KGMusic$c.smali`、`j1.smali` | `getNearestSongQualityHash`、`getSqHash`、`getHashSuper` |
| 上游哈希 JSON 键 | `MusicInfo$DataBean$c.smali`、`KGSong.smali`、`lq0/d.smali` | `@SerializedName("hash_viper_*")`、`optString("hashViper*")`、`optString("hash_flac")` |
| 取流参数与 `viper_clear2` | `smali_classes3/com/kugou/common/filemanager/protocol/UrlRequestor.smali`、`filemanager/job/o.smali`、`FileManager.smali`、`KGFile.smali` | `UrlRequestor.p(IZ)`、`Q(Z)`、`D` 字段；`KGFile.L2()`（`-bws`）；`job/o.M` 置 `flac` |
| 超清回退灰度开关 | `com/kugou/android/app/player/utils/w1.smali`、`KGConfigKeys.smali`、`zi5/f0.smali` | `R0/U0/S0/T0/X0/Y0`；`listen_switch.vipper_clear.first_show_open`、`listen.switchparam.viper_clear_enable`、`listen.switchparam.disable_viper_32` |
| 会员/资产权益 | `QualityFeeUtils.smali`、`vh3/a.smali`、`gr3/m0.smali`、`SVIPAssetsExtInfo.smali` | `B`、`n`、`D`；`W1`、`M0`、`j3`；`user_right_type` |
| 播放分流与音效控制 | `smali_classes20/com/kugou/framework/service/KGPlayerManager.smali`、`PlaybackFeedbackPcmManager.smali`、`PlaybackServiceUtil.smali`、`kgplayer/b.smali` | `S3`（已全文核对）、`W9`、`cc`、`cd`、`dd`、`Qb`；`B6`、`c7`、`songQualitySupportSpeedAndPitch`；`T1` |
| AudioTypeInfo 参数 | `smali_classes22/com/kugou/common/player/kugouplayer/AudioTypeInfo.smali` | `setViperNaturalSoundEnable`（192k/96k 探测）、`setSRFlag`、`setPlayFormat`（Float32）、`setPanoramic3p0`、`setMasterFxPolicy`（`listen.switchparam.master_fx_policy` 默认 0x12） |
| 超清 SR 模型 | `smali_classes14/com/kugou/android/app/eq/songquality/res/QualitySaveModelHelper*.smali` | `t()`、`A()`（默认 URL/模型名/MD5）、`l()`（下载与校验） |
| 效果链与原生引擎 | `an3/c.smali`（36 槽 `k()`）、`effect/AudioEffect.smali`、`EffectInstanceCreator.smali`、`DRLEffect.smali`、`ViPERCreativeCore.smali` | `k()`、`i0()`、`o()`；`EFFECT_DRLEffect=0x64726c65` 等常量 |
| 全景声3.0 与上混资源下发 | `app/player/utils/g2.smali`、`f4.smali`、`f4$f.smali`、`ViperAtmos3SoLoader.smali`、`ViperUpmixSoLoader.smali`、`KGSpatialAudioManager.smali` | `g2.d`、`f4$f` 四套 XML、`PANO_TRACK_MODE_*`、`MTTC_PANORAMIC3P0`、MD5 校验与下一进程重试 |
| 离线 WAV 渲染与 USB/DSD | `filemanager/job/c$a.smali`、`c$c.smali`、`com/kugou/framework/service/util/h1.smali`、`DSDSettingFragment.smali`、`UsbSoundCardController` | `setSaveToWavFile`、`playtype=1002`、`audioType=29/30/31/1` |

## 八、未实测与保留项

1. 所有取流参数组合（尤其是 `viper_clear2` 的实际编码码率、内部采样率与容器格式，`viper_hifi`/`viper_atmos3` 上游返回的编码格式）未做真实账号在线抓包验证，引用到生产接口前建议用有效标准版 SVIP token 做一次脱敏探针验证（探针需同步过滤 `token`、`vip_token`、`userid`）。
2. `QualitySaveModelHelper` 中 `9400`/`9500` 平台键与天玑芯片型号的对应关系，系依据键值与模型文件名后缀的强语义推断（`hj/h.o()/m()` 为 Lazy 初始化，未展开底层系统属性匹配字符串）。
3. 回退链中 `W(53)` 失败后指向 `q0(74 索尼 360RA L3)` 系 `KGMusic.getNearestSongQualityHash` 的 smali 原文事实；由于该跳转之后还会检查索尼 360RA 系列自身的 `w1.v0()` 与资源存在性，实际落地音质仍取决于灰度开关与歌曲哈希列表。
