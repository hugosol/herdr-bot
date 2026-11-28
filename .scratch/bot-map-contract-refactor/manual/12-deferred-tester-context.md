# 12: 延期 tester：定义、发起、输入与角色上下文验收

**What to build:** 后续 tester 专项手动领取本票，在真实安装及公开黑盒入口核实定义、独立 Task、Map 管理者准备、初始 Skill/输入和资料供给；不把产品受控回归当作原生通过。

**Delivers:** P1, P2, P3, P4, P9, P10, P33, P34, P35, P36, P37, P42, P46, P59

**Blocked by:** 08 落地创建map资产、唯一资料与选择性迁移交接; 11 手动：两仓工具协议与角色接入联调

**Status:** in-progress

**执行方式：** 延期至 tester 专项，不纳入本轮 TDD 执行队列；仅手动选择执行。

**Target project:** `E:/Developer/myhub/herdr-bot-tester`（独立专项，不是当前自动仓库清单成员）。

## 权威与范围

来源：[批准契约](../contract.md)、[spec](../spec.md)。实施前读取适用的[结构权威](../lighthouse/02-definition-schema.md)、[调用/模块决定](../lighthouse/03-call-context-design.md)及[最终提示词正文](../lighthouse/04-coherent-prompts.md)，后续 Traverse 修订优先；迁移/切换另读[清单政策](../lighthouse/01-flow-inventory.md)、[复用方法](../lighthouse/05-reusable-migration.md)和[切换边界](../lighthouse/07-cutover-handoff.md)。不从早期候选或本票摘要重新创作业务语义。

测试前遵循所在仓库的测试约定。产品的新增行为采用公开 S1/S2/S3/S4 及独立字面预期/真实文件；不增加测试专用 seam，不用私有算法计算期望。源码路径不作为交付契约。

## Acceptance criteria

- [ ] 延期至 tester 专项，不纳入本轮 TDD 执行队列。本票目标项目为 herdr-bot-tester，可修改该项目的相关场景并执行；它不是当前 repositories.json 的第三个开发仓，开始前由操作者另行准备其合规 worktree/分支和所需授权，不阻塞 01–10。
- [ ] 拥有 check-http-basics 的 bot-definition 新契约 case：独立新四字段字面对象、草稿/目标规则、旧字段拒绝与拒绝后持久不变；旧脚本通过不能视为新覆盖。
- [ ] 复用 accept-paired-task-launch 等发起入口，补齐独立/节点对照、实际 Skill 加载、初始输入、Bot 索引不注入与实现资料供给；直接 Map 在无 Bot/必需材料未齐时确实启动管理者，准备/派发工具按新规则运行。
- [ ] 真实节点取得背景、委托、实际材料/输出要求与条件式业务资料入口；词典每消息同快照且不任意改写用户输入/路径/报告。创建map 独立 Task 与节点实际资料入口可达，实际业务遵从仍交用户，不以存在文件证明已阅读。
- [ ] 本票仅拥有首次发起/加载格的 P34/P35/P37；恢复及嵌套/chief 工具格归 13。OMP/Pi 和要求的宿主组合分别取证；未选择、native-only、缺安装/权限/认证、清理失败和原始失败保持未验证，不用产品绿补格。
- [ ] 保存 tester 源码/锁文件身份、产品/toolkit worktree及产物来源、安装版本、原生会话/实际工具回执、公开读回、文件和所属进程退出。回填 P59 对应专项结果，保留 13 及人工/现场未验项。

## 检查与证据

从操作者准备的 tester worktree 执行，先按其 README 和场景 `--help` 确认参数。统一显式绑定 `$BOT`、`$TOOLKIT`、本轮构建后端与新的证据目录，不推测邻接 checkout。

先执行 `python "$TESTER/run.py" --herdr-bot-worktree "$BOT" check-http-basics --help`，按该入口的实际参数要求绑定本轮独占后端/fixture 和新证据目录，再执行新 Bot case。配对入口为 `python "$TESTER/run.py" --herdr-bot-worktree "$BOT" accept-paired-task-launch --toolkit-worktree "$TOOLKIT" --backend "$BACKEND" --isolated-config "$CONFIG" --combinations all --cases all --evidence-dir "$NEW_EVIDENCE"`。所有变量均由操作者显式设置为本专项拥有的绝对路径；不得使用默认生产数据/会话，发布本票不执行这些命令。

场景补丁的定向设施自测、各仓适用产品/工具包检查与原生场景结果分列；设施自测零退出不代表原生覆盖。沿用既有资源隔离、数值回环、原生确认、所拥有进程退出及原始错误保留约定。

## 覆盖及测试所有权

[逐 promise 覆盖分区](../tickets.md#coverage-partition)中标为 12 的每个 case 由本票负责编写、维护和取证；不同证据层级不能互相补格。若一个 case 同时证明多个 promise，引用同一份证据，不复制测试。依赖票提供能力，不自动承担本票的验收 case。

本票的 Delivers 仅指所负责 coverage；有延期 tester、人工或操作核验的 promise 不能因本票完成就宣告整体通过。发现批准 seam/promise 不成立先修订契约，不通过缩小本票或弱化断言消除失败。

## Comments

### 2026-11-28 专项开发与校验

用户已手动证明 ticket 11 的两仓接通并修复失效 case，本轮接受该前置事实，不重复执行 ticket 11。Tester 专项分支为 `ticket/12-deferred-tester-context`。

已实现四字段 Bot HTTP case，以及独立 Task、直接 Map 管理者、普通/结束节点与创建map三个发布 Task/节点的首次上下文场景，更新既有功能地图。最新 `created_map` 修订优先于旧摘要。

定向设施自测 9 项通过；真实 HTTP 两格通过，含 33 次拒绝后持久不变检查。最终原生 12 格中独立 Task 四配对通过，其余 8 格失败：7 格发现实际工具 schema 丢失类型/文件条目约束，Pi/TUI 的 Map 格另有实际 `agent_pane_busy` 启动失败。所有格清理无误，保留原始失败、实际部分效果、原生回执和来源身份，不补成通过。保持 `in-progress`，未提交或合并。

P59 本轮结果见 tester [README](E:/Developer/myhub/herdr-bot-tester/README.md#ticket-12-首次上下文专项)，分类证据为 `C:/Users/hugos/AppData/Local/Temp/t12-wvb7wgzx/ticket12-result.json`。原生最终结果在同根 `native-final/summary.json`，HTTP 在 `http-final/summary.json`。Ticket 13、未选旧格、全仓检查、真实模型业务效果、用户确认及现场切换仍未验证。本轮未修改产品/toolkit 实现，不以受控机制结果宣布整体契约完成。

### 用户决定：保留防强转策略，调整行为验收

用户批准不新增 framework 类型校验器，保留 adapter 放宽原生校验、业务入口拒绝错误原始参数的设计。Tester 不再将模型 schema 的 boolean／array／items 表示作为通过条件；仍核对实际角色、公开工具与参数说明，并在原生调用中验证非法参数明确拒绝、无 workflow 请求或状态副作用，合法参数及真实文件正常交付。使用新证据目录继续七个原受 schema 断言阻挡的格；旧失败结果保留，Pi/TUI Map 的 `agent_pane_busy` 单独待查，不重试或补绿。

调整后，定向 `accept-paired-task-launch.test.py` 三项设施检查通过；三格 Map 与四格发布场景均通过。三格 Map 共验证 18 次原生非法参数拒绝，回执均为错误、无 workflow POST、公开 Run／报告不变；合法文件绑定与实际输出文件报告正常保存。七格均无清理错误，所属进程退出，两个运行期间 tester 未改变。证据为 `C:/Users/hugos/AppData/Local/Temp/t12-behavior-xgg_ej4m/behavior-result.json`，原始矩阵分别在同根 `native-six/summary.json`、`native-pi-published/summary.json`。

原生入口因 `native-only` 子集仍返回 1，不表示完整矩阵通过。Pi/TUI Map 未重跑；原启动失败、ticket 13、全仓检查及真实业务验收仍未完成。保持 `in-progress`，未改产品/toolkit，未提交。

### 2026-11-28 当前覆盖与续接点

用例已实现到本票主要验收范围，但尚不能宣告全部覆盖并通过。以下为不同批次的现有证据，不合并冒充一次完整专项通过；上方初次运行的 schema 断言失败保留为历史结果。

| 本票范围 | 当前结果 | 证据 |
| --- | --- | --- |
| Bot 四字段、草稿／目标、旧字段拒绝及拒绝后持久不变 | 已覆盖并通过，含 33 次保存拒绝 | `t12-wvb7wgzx/http-final/summary.json` |
| 独立 Task 的 Skill、首次输入、Bot 索引排除与实现资料 | OMP/Pi × TUI/App 四配对通过 | `t12-wvb7wgzx/native-final/summary.json` 的 `task-context` |
| Map 管理者真实启动、输入准备、派发、普通／结束节点上下文 | OMP/TUI、OMP/App、Pi/App 通过；Pi/TUI 启动失败 | `t12-behavior-xgg_ej4m/native-six/summary.json`；Pi/TUI 原失败见下文 |
| 创建map 三个发布 Task／节点的实际资料入口 | 四配对通过 | `t12-behavior-xgg_ej4m/native-six/summary.json`、`native-pi-published/summary.json` 的 `published-create-map` |
| 非法参数拒绝、无 workflow POST／公开状态副作用与合法文件正对照 | 三格 Map 共 18 次非法调用正确拒绝，合法准备和实际文件报告通过 | `t12-behavior-xgg_ej4m/behavior-result.json` 及逐格 `argumentRejections`、`toolReceipts` |
| 源码／锁文件／产物／安装身份、原生会话回执、公开读回与退出记录 | 已保存并回填；调整后七格均清理无误、所属进程退出 | 各运行的 `tester-run.json`、`summary.json` 与逐格 `evidence.json` |

表内目录均位于 `C:/Users/hugos/AppData/Local/Temp/`，临时证据不保证跨机器或永久保留。

**本票剩余未通过格：** `map-context / pi-tui`。Case 已存在，不是漏写；原运行在管理者启动阶段返回 HTTP 500、`agent_pane_busy: agent target pane w2:p2 is not an available shell`，因此这一配对的后续准备、派发及节点断言尚未走完。原始证据为 `C:/Users/hugos/AppData/Local/Temp/t12-wvb7wgzx/native-final/map-context-pi-tui/evidence.json`。问题已记录到 tester README 的“待排查：Pi/TUI 管理者启动失败”，未修复、未重试，不以另外三配对补格。

**续接边界：** 后续先定位并处理该启动失败，再定向执行这一格，按实际结果取证。本轮仅运行定向设施检查及 `native-only` 场景，产品／工具包适用检查未在本轮补跑，不能声明完整专项检查全部通过。Ticket 13 的恢复／嵌套／chief 与 ticket 14 的真实业务遵从及现场操作不属于本票漏项，继续分别保留。状态维持 `in-progress`，不勾选整体完成，不关闭本票。
