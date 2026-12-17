# Rust Suite 验收记录

[合同](../contract.md)的整体验收未通过。两仓代码已落地。以下结果区分原生机制、真实外部能力和人工判断。所有原生模型请求均使用本轮独占的数值回环受控 provider。它能指定工具调用并观察结果，不能证明模型会自主选择这些调用。没有访问个人认证、现有浏览器会话或在线模型，没有安装外部工具。

## 证据位置

- herdr-bot 的 [Suite 与 Task 编辑器](browser.log)使用真实后端和受控 Herdr。原目录的 npm 前置检查因 `backend/tests/pi_durable/proxy.rs:84` 的 `node:http` 报错；把浏览器测试、网络检查脚本、静态页面和所需配置复制到独立部署后运行原 npm 前置检查和 `npm --prefix frontend run test:browser -- suites/rustSuite.spec.ts --workers=1` 通过。这不表示原仓的网络检查通过。
- [生产后端 Direct Chat](hb8-cdo2ayzh.json)使用 `cargo build --manifest-path backend/Cargo.toml --locked --offline --bin herdr-bot` 产物、真实 OMP、无 pstack 的独立部署。两次 Windows Job 主动结束后均无活动进程，清理错误为空。较早的 `hb8-7bfg42g9.json` 保留了验收器初始的 `status: unverified`，以末次记录为准。
- 以下 `PP` 指 `pi-pidgin/.scratch/rust-omp-suite/evidence/`。`PP/final/check.log` 记录 `bun run typecheck`、`bun run rust:check`、`bun run rust:upstream -- --local <rust-skills>` 和 `bun test tests/rust tests/suite-generation`。43 项通过。固定来源为 `actionbook/rust-skills` 的 `5c40d3ad785193231b7d0dbfb8e1eb447e5edd94`。上游插件声明 MIT，该提交没有独立 LICENSE，交付使用附带署名的标准 MIT 文本。
- `N` 指 `PP/native-final/`。Bun 1.4.4、OMP 19.7.0。设置 `RUST_SUITE_EVIDENCE_DIR` 为新的绝对目录，运行 `bun test tests/harness-dock/rust-tools.test.ts tests/harness-dock/rust-project.test.ts tests/harness-dock/rust-suite.test.ts tests/harness-dock/rust-terminal.test.ts`。7 项通过，`N/check.log`。各子目录保留 `sessions.json`，包含原生请求和回执。`PP/native-assembled/check.log` 的重命名预览首次断言失败，原生回执实际报告文件和编辑数，不回显目标名。最终核对两个编辑和文件未改变。
- `PP/external/missing-tools/availability.json` 记录独立 OMP 中各公开入口及工具缺项。`PP/external/check.log` 只证明离线路径，不能证明联网、真实审计或模型对缺项的说明。

## 逐项判定

| 条款 | 结论 | 观察与未覆盖范围 |
| --- | --- | --- |
| P1 | 通过 | 编辑器可选 Rust，Pi 不兼容。Direct Chat 从独立套件读取所有权技能与 E0382 相对资料。 |
| P2 | 通过 | 仅启动没有初始投递或模型轮次；带初始 Skill 的另一 Chat 有实际展开与工具读回。 |
| P3 | 通过 | `N/routing` 干净主会话第一条 E0382 有新增指引。 |
| P4 | 自动通过，H1 待验 | `N/terminal` 对比 120×32 下开关、切换目录与恢复后的实际终端行和消息记录。 |
| P5 | 通过 | `N/routing` 关闭后匹配输入无新增贡献，手动所有权 Skill 和 `/docs` 可用，历史和关闭状态保留。 |
| P6 | 通过 | `N/routing`、`N/terminal` 分别恢复两种值，Direct 恢复也未重放初始输入。 |
| P7 | 通过 | 未解析依赖项目中启动、移动、开关、恢复无 Cargo 调用、提醒或生成文件；另有 Cargo 探针可用性正对照。 |
| P8 | 通过 | `N/routing` 实际新增贡献对照 E0382、HOW TO USE TOKIO、今天天气怎么样、明天几点开会。 |
| P9 | 未验证 | 已交付错误优先和领域联合路由。受控读取不证明真实模型自主读取正确技能。 |
| P10 | 未验证，H2 缺资料 | 没有获授权的真实模型请求，不能判断比较、跨层建议及置信度。 |
| P11 | 机制通过，H2 缺资料 | `N/delegation/meta-parallel-overlap.json` 和父子历史证明并发、三份返回和父会话汇总路径。回答由受控 provider 指定，非真实综合质量。 |
| P12 | 通过 | `PP/dock-native-second/delegation` 原低档父会话产生高档子请求。修复后 `N/delegation` 的研究角色为 A/low，三层分析为 B/high，分别与父请求一致。 |
| P13 | 通过 | `N/index` 读取三层和七个领域的实际 Skill。离线测试核对相对 E0382 示例 SHA-256、来源和许可。 |
| P14 | 通过 | `N/rust-tools` 真实 rust-analyzer 返回定义行 4、调用行 3、Trait 实现行 3、符号和两处重命名影响；Cargo 返回 unit 依赖边。 |
| P15 | 通过 | 同目录真实规范来源和命名规则对照 Clippy 第 5 行布尔表达式诊断和建议。未运行完整审计。 |
| P16 | 机制通过 | 两个 unsafe 入口读到实际裸指针示例、非空和对齐清单。没有把清单当工具发现。未验证自主审查结论。 |
| P17 | 未完整验证 | 运行五种查询的入口，无法验收真实资料版本、签名、来源及回退结果。 |
| P18 | 未验证 | 缺少 `actionbook-mcp`、`agent-browser` 和对外查询授权。 |
| P19 | 未验证 | 缺少 CLI，不能用其他浏览器替代两会话隔离。 |
| P20 | 缓存边界通过 | `tests/rust/cache.test.ts` 验证空页、错误、限流、错误版本和抓取失败不会回写有效缓存。未证明真实抓取器提取。 |
| P21 | 通过 | 真实独立进程命中缓存，版本与条目隔离。 |
| P22 | 通过 | 五种来源的到期边界、强制刷新、刷新失败无陈旧命中。 |
| P23 | 通过 | 缓存状态与已知资料相符，`N/rust-local-cache` 中原生命令无模型请求。 |
| P24 | 通过 | 默认过期、指定 crate、全部三种清理范围以及无关文件保留。 |
| P25 | 未完整验证 | 已运行默认和四种审计模式入口。缺少 cargo-audit、cargo-geiger、可用的 Miri、Rudra、Lockbud、AtomVChecker，无法取得真实审计回执。 |
| P26 | 部分验证 | 缺项环境下仍能读取基础技能。没有已安装工具的成功、部分执行和失败对照。 |
| P27 | 部分验证 | 独立部署缺工具仍能启动、调用、恢复。未安装依赖；未取得所有进程的完整安装前后版本监控。 |
| P28 | 机制通过 | `N/project` 对比普通提问、明确中文创建请求和同步命令，后两者分别发布到独立项目。受控模型不证明自主选择。 |
| P29 | 通过 | `tests/rust/project.test.ts` 使用真实 Cargo workspace 核对直接普通及开发依赖，排除仅传递和构建依赖。 |
| P30 | 通过 | 选择多个名称、跳过、缺项、强制替换，其他版本未变。 |
| P31 | 通过 | 两个成员共享根，独立工程写自己目录。 |
| P32 | 通过 | 预置同名 axum 0.7.9 和 0.8.1 的本地 Cargo 样本，版本、来源、API 参考独立并存。不是线上 Axum 文档验收。 |
| P33 | 机制通过 | 不同成员和别名解析到正确版本，缺锁或歧义拒绝猜测。`N/project` 另有成员读取根目录内容。 |
| P34 | 部分验证 | `--from-source` 读取本地库、离线 Cargo、受控 provider 和本地文件。没有独立全网流量取证。 |
| P35 | 机制通过，H3 待验 | `N/project` 保留 Cargo.lock、ledger.rs、llms.txt、SKILL.md、references/api.md、会话及读回。内容由受控 provider 提供，不能证明真实生成质量。 |
| P36 | 部分验证 | 已验证选择性替换、缺失参考修复、无效资料失败和保留集。未验证真实 Agent 在线更新与修复。 |
| P37 | 本地机制通过 | 未确认仅预览，确认才可清理指定版本或全部。验证手写技能、修改过的资料、其他项目及版本保留。未证明真实模型自主等待确认。 |
| P38 | 通过 | `N/project` 同一原生会话先缺少后发布，再读到 receipt_f26c。 |
| P39 | 通过 | Direct 真实 Chat 首次读取项目参考，恢复后手动 Skill 真实展开。`N/project` 另验新发起、恢复和其他项目诱饵隔离。 |
| P40 | 通过 | 成员启动参数无根项目目录，也无成员副本；当前成员 lookup 返回根技能并读取成功。 |
| P41 | 通过 | 真实 Git 检查忽略、已有规则不重复、私有 exclude 不替代共享规则；第二 checkout 只有共享规则，无生成结果。 |
| P42 | 通过 | [隔离副本](isolation.log)分别更新固定快照、强制更新项目技能、清理缓存，核对另外两棵目录的摘要不变。 |
| P43 | 机制通过 | `N/project` 两种入口都由 OMP 实际读取 Markdown、本地源码，写入草稿并调用发布。流程由受控 provider 驱动，不证明模型自主完成。 |

## 人工判断与外部条件

- H1：对照 `N/terminal/fresh.svg`、`fresh-off.svg`、`fresh-on.svg`、`resume-on.svg` 和 `resume-off.svg`。这些是终端单元格还原，原始颜色和控制序列见同目录 `.ansi`。核对标识、编辑区和反馈是否易辨认。
- H2：授权隔离真实模型后仍须执行 P9、P10、P11，保留自然问题、自主读取、各角色原始回执、最终回答和依据。不能用现有受控回答签收。
- H3：`N/project` 的本地样本可核对生成目录、链接与输入。真实开发效用仍需真实模型生成及实际使用对照。没有把机械文本当作人工认可。
