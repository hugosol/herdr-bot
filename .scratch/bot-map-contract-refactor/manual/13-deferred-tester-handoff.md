# 13: 延期 tester：成果、嵌套、chief、脚本与恢复验收

**What to build:** 后续 tester 专项手动领取本票，补齐新公开成果、嵌套及 chief 交接、脚本和恢复的原生/黑盒覆盖，分别保留成功、拒绝、部分效果和未覆盖事实。

**Delivers:** P7, P12, P15, P16, P18, P19, P20, P21, P22, P23, P24, P25, P27, P28, P29, P34, P35, P37, P38, P39, P52, P56, P57, P59

**Blocked by:** 11 手动：两仓工具协议与角色接入联调

**Status:** in-progress

**执行方式：** 延期至 tester 专项，不纳入本轮 TDD 执行队列；仅手动选择执行。

**Target project:** `E:/Developer/myhub/herdr-bot-tester`（独立专项，不是当前自动仓库清单成员）。

## 权威与范围

来源：[批准契约](../contract.md)、[spec](../spec.md)。实施前读取适用的[结构权威](../lighthouse/02-definition-schema.md)、[调用/模块决定](../lighthouse/03-call-context-design.md)及[最终提示词正文](../lighthouse/04-coherent-prompts.md)，后续 Traverse 修订优先；迁移/切换另读[清单政策](../lighthouse/01-flow-inventory.md)、[复用方法](../lighthouse/05-reusable-migration.md)和[切换边界](../lighthouse/07-cutover-handoff.md)。不从早期候选或本票摘要重新创作业务语义。

测试前遵循所在仓库的测试约定。产品的新增行为采用公开 S1/S2/S3/S4 及独立字面预期/真实文件；不增加测试专用 seam，不用私有算法计算期望。源码路径不作为交付契约。

## Acceptance criteria

- [ ] 延期至 tester 专项，不纳入本轮 TDD 执行队列。目标项目为 herdr-bot-tester；开发票和 11 不等待本票。开始前操作者准备 tester 专项 worktree/分支、安装和逐项授权，不动用户现有修改。
- [ ] 复用嵌套 workflow/材料、成果批准与生命周期入口，拥有 P7/P12/P15/P16/P18–P21 的原生格：公开同名接口、冻结跨动作、finish 参数/拒绝、正式文件取自子 Run、父批准/报告/complete 独立、中途无文件和结束节点角色。
- [ ] 复用 accept-paired-chief-run 及相应 chief 场景，拥有 P22–P25/P28 的原生预览确认、Task/Map 文件交付、无文件失败/受阻和接替报告读取；不新增统一 success-finish 门禁，不以文字 deliverables 推导文件。
- [ ] P27/P29 原生 Run 和 chief 路径的保存/通知失败及部分效果分别取证，保持工具回执与实际文件/记录；不自动重投、重做业务或用新运行覆盖原始失败。
- [ ] P34/P35/P37 本票拥有嵌套双角色、chief 两路径、恢复、approve/report/finish/chief 工具实际加载/消费格。P52/P56/P57 仅适配确实受影响的既有生命周期/恢复格，核对保留历史不延续旧委派或旧 Run 权限；不扩建通用恢复平台。首次发起格归 12。
- [ ] P38/P39 复用 accept-rust-script-bots、check-revise-bot-guides 等受影响 case，验证实际 Bun、HTTP、revision、文件及部分效果；不借此迁移其他流程的业务语义。
- [ ] 两宿主及场景规定的完整组合分别满足原生/真实模型证据要求；受控 provider 只证明机制。缺授权、未跑格、过滤、宿主/清理失败不算通过，业务质量人工签收不能补缺。
- [ ] 场景 case 名、参数及独立预期在实施时核对并补齐，不能仅重跑旧场景。证据记录覆盖到 P 编号、源码/安装/产物来源、原生工具/确认/历史、公开父子/chief 状态、文件字节和退出清理，并回填 P59。

## 检查与证据

从 tester 专项 worktree 使用 `python "$TESTER/run.py" --herdr-bot-worktree "$BOT" <具名场景> --help` 核实真实参数，再按产品测试指引补齐绝对 `$BACKEND`、`$TOOLKIT`、安装路径、获授权模型声明及新证据目录。复用入口包括 `accept-paired-chief-run`、`accept-node-approval-report`、`accept-workflow-nesting-roles`、`accept-workflow-nesting-recovery`、`accept-rust-script-bots`、`check-revise-bot-guides`，按各自实际 coverage 选择并补齐新契约 case，不以名称相近推断已覆盖。

每个受影响场景的设施自测、bot 对应产品回归、toolkit 对应协议/dock 和原生结果分别归档。不得先运行全部旧专项来猜覆盖；按本票 case 分组逐项执行，失败保留、未运行明确列出。只使用拥有的进程/状态和安全壳，不授权真实关机、真实模型网络、用户认证或已有会话。

## 覆盖及测试所有权

[逐 promise 覆盖分区](../tickets.md#coverage-partition)中标为 13 的每个 case 由本票负责编写、维护和取证；不同证据层级不能互相补格。若一个 case 同时证明多个 promise，引用同一份证据，不复制测试。依赖票提供能力，不自动承担本票的验收 case。

本票的 Delivers 仅指所负责 coverage；有延期 tester、人工或操作核验的 promise 不能因本票完成就宣告整体通过。发现批准 seam/promise 不成立先修订契约，不通过缩小本票或弱化断言消除失败。

## Comments

### 2026-11-28 执行范围确认

用户手动选择本票，明确复用 herdr-bot、my-agent-toolkit、herdr-bot-tester 当前工作区，不另建 worktree／分支；ticket 12 已停止且代码已提交。开始时三个工作区均无未提交修改。此决定取代本票关于另备 worktree／分支的操作要求，不授权改动无关现场。

沿用 ticket 12 记录的用户确认，ticket 11 手动联调前置已满足，本轮不重复认证。先开发测试并执行定向设施／代码检查；原生宿主、真实模型、桌面和网络等验收分别遵循专项授权，缺格保留未验证，局部通过不关闭整票。保留 ticket 12 的 Pi/TUI `agent_pane_busy` 原始失败，不重跑或补绿。

实现按既有嵌套／成果生命周期、chief／恢复、Bun／修订场景分组，不新增统一验收平台。Run 文件绑定仍为 `{id,path}`，批准、保存报告、通知、complete 和 finish 分别取证。

### 本轮开发与定向校验结果

| Promise 范围 | 已开发 case | 本轮证据层级与结果 |
| --- | --- | --- |
| P7/P12/P15/P16/P18–P21/P34/P37 | 嵌套同名材料、冻结图、普通／子 Run 无文件中途报告、无文件 finish、七类文件拒绝、公开子集、批准／报告／complete 独立及结束节点角色 | 设施自测通过；OMP/Pi TUI 原生 case 未运行，不外推 App |
| P35/P52/P56/P57 的嵌套部分 | 新进程恢复、实际文件与历史保留、原生双角色和替换后端后的旧权限拒绝 | 设施自测通过；真实模型恢复未运行 |
| P22–P25/P28/P34/P35/P37 | `task-handoff`、`map-handoff`，含原生预览确认、结构化文件、陌生报告与文件读取、无文件结果分类 | 新配对 case 已开发；四组合的原生格全部未运行 |
| P27/P29 的 Run/chief 部分及 P52/P56/P57 的 chief 部分 | `report-faults`、`chief-faults`、`chief-cutover` | 设施／外部 CLI 边界通过；实际原生调用及清理矩阵未运行 |
| P38/P39 与脚本 P29 | `bun-context`、`bun-roundtrip`、`bun-rejections`、`bun-partial`、`revision-wiring` | 真实 Bun 1.4.4、生产 HTTP、独立文件／revision 与部分效果五格通过 |
| P59 | 分层结果、原始失败、来源及未验项 | 已回填，不代表全部 promise 完成 |

最后一次代码编辑后，8 个定向设施测试文件共 34 项通过。命令和实际 case 参数见 tester [README 的 Ticket 13 专项](E:/Developer/myhub/herdr-bot-tester/README.md#ticket-13-成果与交接专项)。本轮只构建了需要的两个安全示例，没有运行两仓全量检查、原生桌面或真实模型。

最终两个本地场景均返回 0，所属后端确认退出、清理无误，运行期间 tester 未改变。各自 `fullCoveragePassed=true` 只涵盖本地入口登记的四个脚本 case 或一个修订 case，不能认证整票。修订接线使用维护中的夹具，不重建退役 wrapper／Task 或宣称已部署原生消费。

本轮证据根为 `C:/Users/hugos/AppData/Local/Temp/t13-handoff-MHFZA4/`。分类结果为 [ticket13-result.json](C:/Users/hugos/AppData/Local/Temp/t13-handoff-MHFZA4/ticket13-result.json)，最终设施日志为 `facility-verified.log`，真实脚本结果为 `script-bots-verified/summary.json`，接线结果为 `revision-wiring-verified/summary.json`；每次运行的 `tester-run.json`、`provenance.json` 和原始 HTTP／文件／进程日志分别保留来源和退出事实。

首次缺少 recorder 的设施失败及脚本夹具 catalog、Workspace、公开 null execution 假设错误均已保留，修正后使用新的独占证据目录检查，不覆盖原始失败。故障代理的 Run／chief 通知开关独立；清理失败也会尝试删除本轮 fixture 凭据文件，最终未留存这些文件。

未验范围仍包括原生完整矩阵、真实模型业务判断、旧 `accept-chief-recovery` resend／中断场景、各仓全量检查、用户业务签收和现场切换。旧恢复入口继承的 pre-ADR0021 身份接入前提不由本轮设施通过补齐。状态保持 `in-progress`，不关闭本票；无可用跨厂商独立复核，实际 worker／reviewer 模型身份未核实。

### 2026-11-29 Chat 身份协议适配

按用户选择，迁移旧 `accept-chief-recovery` 及其共用的 chief entry、reports、Map、Task 和 authority 调用方。Chat ID 用于业务归属，原生 Session ID 用于历史与进程；Resume 明确选择 `{chatId,sessionId,agentType}`。移除用旧原生 ID 手动 register 来恢复旧身份的操作。原生重新接入检查新 Chat 无旧权限，后端重启后通过显式 Resume 重新接入。凭据只在内存中保留，故障代理不把登记 token 或回调异常中的 token 写入证据。

最后一次代码修改后，`self_test.py` 的 8 个受影响文件共 40 项通过。命令见 tester [README 身份适配记录](E:/Developer/myhub/herdr-bot-tester/README.md#chief-chat-身份协议适配)，日志为 `C:/Users/hugos/AppData/Local/Temp/t13-chat-id-fG2w8v/facility.log`。这补齐了前段记录的身份协议迁移缺口，不改写此前运行的原始证据。真实模型、安装宿主及完整恢复矩阵仍未运行，本票不关闭。

继承的 Map creator 用例另有退役资产引用及旧节点报告确认界面，未在本次身份协议修复中重建。它们不作为原生通过证据。
