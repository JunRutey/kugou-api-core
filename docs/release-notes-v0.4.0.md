# kugou-api-core v0.4.0

> 基于官方 **KugouPlayer 22.0.0（arm64）** 与 **KugouTV v2.1.2** 两个 APK 的静态逆向取证，核对并升级标准版（`identity=standard`）Rust 服务内核：身份/签名/VIP 协议对齐官方链路，音质体系扩展到 HiFi 以上与蝰蛇全档位，并补充会员音质权益诊断。
>
> 对应提交：`10f2454`（及本发行说明与 Release 工作流改进提交）。完整变更 diff 与两张专项研究报告见 `docs/research/`。

---

## 一、新增（Added）

| 模块 | 新增内容 |
|---|---|
| `/user/info` | 新路由（已在 `src/modules/mod.rs` 注册）。Standard 走官方 V2 `POST https://relationuser.kugou.com/v2/get_my_userinfo`（query `plat=1` + 秒级 `clienttime`，body 仅 `{userid, p, source:0}`，`p` 内 `clienttime` 与 query 为同一秒级值；RSA `p` 使用标准公钥）；Lite 保持概念版 v1。 |
| `/user/vip/detail` Standard | 主查询改为官方 V3 `/vipos/v1/vip_info/detail/query`，失败回退官方 V2 `/vip/user/vipinfoV2`，再退 `/v3/get_my_info` 与 `/user/info`；`membership_summary` 严格保持 6 字段（`identity`/`is_member`/`member_type`/`level`/`growth_score`/`level_source`），兼容 `vipinfo` 嵌套读取，排除 `vip_type=5`，永不输出 `SVIP 0`/`VIP 0`，不输出展示文案、不泄露 token。 |
| `/user/vip/detail` Standard `data.quality_rights` | 平级新增音质权益诊断（**Lite 不注入**，不影响 `membership_summary` 6 字段契约）：跨主/后备响应与 `vipinfo` 解析 `user_type`、`vip_type`、`m_type`、`vip_assets_expand_info.user_right_type`（兼容 JSON 字符串），按官方 `QualityFeeUtils.B/D` 输出各 tier 门槛与 `account_eligible_hint`。规则：蝰蛇全家/杜比/索尼360 默认 tier 3 要求 `user_type & 16`；`vip_type==6` 时资产位 `1/2/4` 分别兜底母带(30)/超清(33)/全景声(9，含 3.0 映射 99)，**蝰蛇HiFi(53) 无资产兜底**。 |
| `quality.rs` 档位元数据 | `SPECS` 由 9 档扩至 **11 档**，新增 `viper_hifi`（`type_id=53`，蝰蛇HiFi）与 `viper_atmos3`（`type_id=99`，蝰蛇全景声3.0）；全档位新增 `type_id` 字段；`320` label 对齐官方 `高品音质`，`super` 记为 `Hi-Res(super)`。`QUALITIES`（`/v6/priv_url` 9 档下标契约数组）**保持不变**。 |
| `quality.rs` 官方语义纯函数 | `requires_client_dsp`、`quality_type_id`、`official_fallback_chain`（官方回退图静态展开：99→9→5→4→3→2→1，30↔33 互备后到 53）、`quality_hash_keys` / `extract_quality_hash` / `official_quality_candidates`（兼容蛇形 `hash_viper_*` 与驼峰 `hashViper*`，严格区分 `hash_flac`/`sqHash` 与 `hash_super`/`hashSuper`）、`official_listen_gate`、`parse_user_right_type`、`vip_quality_rights`。默认保守 `fallback_chain` 行为不变。 |
| `/song/url` 参数与响应 | 抽出公开 `build_song_url_options` 与 `apply_song_url_response`；新增 opt-in 参数 `usable_quality`（显式数值 `type_id` 优先）、`usable_quality_auto=1`（按请求 `quality` 自动映射官方数值 type）、`quality_demotion=1`（传字符串 `"1"`，`"0"` 不误判）。`quality_info` 新增 `type_id` 与 `requires_client_dsp`；`viper_clear2` 在 `requested` 中保留精确原串，家族归一 `viper_clear`。默认均不发送新参数以保持既有行为。 |
| `/privilege/lite` | 上游 `qualities` 查询数组补 `viper_hifi`/`viper_atmos3`；`quality_capabilities.options` 新增 `type_id`、`default_listen_gate`、`requires_client_dsp` 并识别这两档（仍 `downloadable=false`，仅诊断）。 |
| 测试与文档 | 3 份脱敏 fixture（`tests/fixtures/`）、`song_url` 本地 `tiny_http` 真实 HTTP 参数/签名契约测试、`quality_rights` 契约测试、新档位/双命名哈希/官方回退链集成测试；新增 `docs/research/kugou-apk-v22-tv-chain-analysis.md`（211 行）与 `docs/research/player-v22-hifi-viper-quality-playback.md`（381 行），更新 `README.md`、`release-notes-v0.3.0.md` 与 `tv-standard-identity.md`。 |

---

## 二、修改（Changed）

- **Standard 身份协议对齐**：`/user/vip/detail` 与 `/user/info` 改走官方 Player 22.0.0 的 V3/V2 链路（此前按概念版 `busi_type=concept` 查询）；Lite 链路完全不变。
- **取流版本字段**：`/song/url`（`/v5/url`）的 `version`/`clientver` 从硬编码 `11430` 修正为身份对应 `clientver`（Standard `20489`，Lite `11430`）；`pid=2`、`page_id=151369488`、`pidversion=3001`、`key` 使用标准 `signKey` 盐与 `appid=1005`；`ppage_id` 仍仅显式传入才透传，不恢复默认注入。
- **报告口径**：`320` 展示名由 `高音质` 改为 `高品音质`；`super` 由 `Super` 改为 `Hi-Res(super)`（官方 `high` 与 `super` 中文 label 同名，故保留区分名）。
- **文档与工作流**：`.github/workflows/release.yml` 在发布 GitHub Release 时优先使用 `docs/release-notes-${TAG}.md` 作为正文，缺失时回退 `--generate-notes`。

---

## 三、破坏性更新（Breaking）

> 本版本**没有**删除任何路由或变更 `membership_summary` 的 6 字段契约，但对直接依赖以下旧行为/旧结构的代码构成破坏性变更：

1. **Standard `/user/vip/detail` 上游协议切换**：主查询由概念版 `/v1/get_union_vip?busi_type=concept` 改为官方 V3 `/vipos/v1/vip_info/detail/query` → V2 `/vip/user/vipinfoV2`。响应中保留的上游原始字段集合与字段层级因此变化（例如 `vip_type`/`user_type`/`vip_assets_expand_info`、嵌套 `vipinfo`）。宿主若直接读取 `data` 里的概念版专属字段（如 `busi_vip` 或概念版 `svip_level` 口径），必须改为读取 `membership_summary`。
2. **`QualitySpec` 结构体新增公开字段 `type_id: i64`**：任何在 Rust 侧直接构造 `QualitySpec` 字面量或位置解构的宿主桥接代码需要补该字段；`SPECS` 长度由 9 变为 11。
3. **音质展示文案变更**：`320` 的 `label` 由 `高音质` 变为 `高品音质`，`super` 由 `Super` 变为 `Hi-Res(super)`；若宿主以 label 精确字符串作为枚举键或缓存键，会失配。应改用 `code` 或 `type_id`。
4. **`normalize_code("viper_clear2")` 由 `None` 变为 `Some("viper_clear")`**：若下游以“是否无法归一化”判断未知档位，需改用 `quality_info.requested` 区分省流变体与常规超清。
5. **Standard `/song/url` 的 `version`/`clientver` 变为 `20489`**：依赖固定 `11430` 做请求指纹、缓存键或代理白名单的下游需要同步调整。

---

## 四、下游适配注意事项（md3Music）

1. **账号模型（P0 跨仓库提醒，必须同步）**
   - `kugou_models.dart`：去掉 `vip_level ?? vip_type` 的旧回退，改为读取 `data.membership_summary.level`（仅正整数且为会员时非空）。
   - `saver_account_stats.dart`：用 `level` 输出 `SVIP $level`，空值显示“暂无数据”。
   - 对应测试：`vipLevel: 6` 的旧 `'VIP 6'` 断言需改为新口径。
2. **蝰蛇档位选择参考 `quality_rights` 而非只看 `member_type`**：tier 3 档位默认看 `user_type & 16`；资产位 `1/2/4` 兜底仅对母带/超清/全景声（含 3.0）生效且要求 `vip_type==6`；`viper_hifi` 无资产兜底。
3. **端侧 DSP 边界提示**：`requires_client_dsp=true` 的档位（母带 VNS、蝰蛇HiFi DRL、超清 SR 96kHz 超分、全景声 3.0 多流 Panoramic）在官方 App 中由原生 `.so` 效果链处理；md3Music 若用普通解码器播放这些链接，**只能按原始码流解码，不会自带蝰蛇 DSP 效果**，建议 UI 给出如实说明，避免用户误解。
4. **省流超清 `viper_clear2`**：响应容器 `extName` 可能被官方置为 `flac`，**不代表编码码率等于普通无损，也不代表端侧已完成超分**；不要用容器/码率推断音质档位覆盖 `quality_info.requested`。
5. **音质键迁移**：`quality_capabilities.options` 与 `quality_info` 已提供 `type_id`，请优先以 `code`/`type_id` 而非 `label` 匹配；`/v6/priv_url` 的 `QUALITIES` 下标数组仍是 9 档，不要把新两档插入该数组。
6. **宿主动态库**：推送后 GitHub Actions 的 `release` 工作流会产出 Linux/Windows CLI 与 Android arm64-v8a、armeabi-v7a、Windows x86_64 的 md3Music 预编译宿主库（含 SHA256），md3Music 构建时直接下载校验，无需本地交叉编译 Rust。

---

## 五、建议（Recommendations）

- **选音质流程**：先用 `/privilege/lite` 的 `quality_capabilities` 与 `/user/vip/detail` 的 `quality_rights` 判断账号与资产权益，再按 `official_fallback_chain` 过滤歌曲实际可用哈希，最后请求 `/song/url`；开启 `usable_quality_auto=1` 时务必传官方数值 `type_id`（如 53/99/33），不要传字符串 label。
- **灰度参数**：`quality_demotion=1` 与 `usable_quality` 均为 opt-in，建议先在 Standard 账号小范围灰度验证服务端分支，稳定后再默认打开。
- **宿主提示文案**：对 `viper_hifi`/`viper_atmos3` 等 `requires_client_dsp=true` 档位，明确提示“需官方客户端原生音效引擎支持”，并区分“音质资源”和“音效市场预设”两个维度。
- **CI**：推送后观察 `ci.yml`（`cargo test --locked`）与 `release.yml`（CLI + host-libs）两条工作流的运行状态；若 host-libs 阶段失败，可单独用 `workflow_dispatch` 指定 `tag=v0.4.0` 重跑。

---

## 六、已知问题与未完成测试（Known Issues）

| 类别 | 说明 |
|---|---|
| 实网探针未执行 | 沙箱无真实标准版 SVIP token，`tests/smoke.rs` 中 7 个实网/凭证探针保持 `ignored`（含 `user_vip_detail_dual_live_probe`）；`viper_hifi`/`viper_atmos3` 的 `quality_vip` 返回结构、`viper_clear2` 的实际编码码率与采样率、`vip_assets_expand_info` 在 V3 响应中的实际下发层级，均为**静态逆向结论**，需有效 SVIP token 做脱敏实网确认。 |
| 逆向方法边界 | 结论来自 Player 22.0.0 / TV v2.1.2 APK 的 smali 与原生库字符串静态取证，未做运行时动态抓包、so 调试或真机 DSP 听感验证；灰度开关可能随服务端配置变化。 |
| 音质诊断非放行 | `quality_rights` 与 `quality_capabilities` 仅如实报告账号侧权益事实，不做权益绕过；`downloadable=false` 的特殊档位只在能力诊断中展示，不开放下载。 |
| `/v6/priv_url` 未扩档 | `QUALITIES` 保持 9 档下标契约不变，`viper_hifi`/`viper_atmos3` 主走 `/v5/url`；若后续实网证实 `/v6/priv_url` 需要新档位，应另开版本并同步下标兼容层。 |
| 原生 DSP 不可移植 | VNS 母带处理、DRL、SRNet `.dla` 超分模型、Panoramic 3.0 多流渲染与 USB/DSD 独占输出均在 App 原生 `.so`/硬件驱动中，Rust 服务内核只提供取流参数与权益信息，无法替代。 |
| 发行状态 | 本说明撰写时沙箱 OAuth 凭据的 git 写操作返回 403，推送与 GitHub Actions 发行尚未完成；恢复授权后推送 `main` 与 `v0.4.0` tag 即可自动触发编译与 Release。 |
