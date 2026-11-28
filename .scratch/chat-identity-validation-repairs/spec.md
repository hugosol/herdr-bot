# Chat 身份改造后的已知验证问题与修复约束

日期：2026-11-28。

本文是修复范围说明，不是已完成修复的声明，也不代替逐项实施票据。本次只记录问题，不修改产品或测试代码。

## 背景与证据边界

Chat 身份改造已实现：持久 `chat_id`、原生会话记录和当前接入资格分离；运行占用复用登记表，token 在一次登记生命周期内不可变。契约见 [ADR 0021](../../docs/adr/0021-chat-identity-and-connection-authority.md)，此前验证结果见 [迁移清单](../../docs/chat-identity-migration.md#实现与验证记录)。

下列失败来自此前实际运行记录，本次整理未重新运行。已知阻断点主要是测试设施、夹具或依赖定义过时，但这不证明阻断点之后的产品逻辑正确；修复设施后必须继续执行原断言，产品缺陷若暴露则修复产品根因。

真实历史数据已在用户确认停服后完成迁移：548 条记录生成独立 Chat ID，元数据与原生路径保留；原历史备份逐字节一致，五处 Run/chief 数据备份内容经 SHA-256 清单核验一致。备份位于 `.data/chat-identity-backup-2026-11-28T04-14-29-918Z/`。不得为修复测试再次重置这些真实数据。重启后的实际历史页面尚未取得本次验证结果。

## 问题归属

| 编号 | 问题 | 所属仓库 | 已知入口或范围 |
| --- | --- | --- | --- |
| V1 | 配对验收生成旧 `suites.mcp_file` 配置 | `herdr-bot-tester` | `scripts/accept-paired-task-launch.py`、`scripts/accept-paired-history-recovery.py` 及其调用的配置生成设施 |
| V2 | 九个 workflow 用例失败 | `herdr-bot` | `backend/tests/workflow/`，Cargo 测试目标 `workflow_dispatch` |
| V3 | `role-input-boundaries` 被旧 Bot 字段阻断 | `my-agent-toolkit` | `tests/workflow-chat/role-input-boundaries.test.ts` 及其加载的 Bot 夹具 |
| V4 | workflow 文档检查失败 | `herdr-bot` | `scripts/check-workflow-docs.mjs` 检查到的文档及定义引用 |

这些路径用于定位入口，不表示实际修改点一定在入口文件内。实施时应追到配置生成器、夹具来源或引用所有者，避免只修改表层调用。

本机仓库位置：

- `E:/Developer/myhub/herdr-bot`
- `E:/Developer/myhub/herdr-bot-tester`
- `E:/Developer/myhub/my-agent-toolkit`

## V1：tester 配对验收配置过时

### 已知现象

隔离验收生成的后端 TOML 仍包含 `[suites] mcp_file`。当前后端不接受该字段，在启动阶段拒绝配置，完整发起与历史恢复场景尚未开始。

问题是 tester 生成的 **herdr-bot 配置结构** 过时，不等于已经确认某个 MCP 服务配置内容错误。现行 Suite 配置采用 `definition_file`、`mcp_directory`、`lsp_directory`、`dap_directory`、`generated_directory` 等字段；应以当前配置解析代码为准。

### 修复方向

1. 从两个入口追踪共享配置生成逻辑，找出旧字段及其依赖的单文件夹具。
2. 按现行资源目录契约生成独占配置和资源文件，保留原场景中的 Suite 选择、默认发现与降级语义。不能仅改字段名而继续写入单文件路径。
3. 同步设施自测与直接调用方，验证生成配置能被当前后端接受，并正确读取所需资源。
4. 使用匹配版本的 bot、toolkit 和已安装宿主，重跑此前受阻的最小配对场景，再分别补齐相关 TUI/App、OMP/Pi 覆盖。未运行组合保持未验证。

### 约束与通过条件

- 不给产品补回 `mcp_file` 兼容，不关闭严格未知字段校验。
- 不通过清空 Suite、禁止所有扩展、跳过启动或绕过接入认证消除失败。
- 默认原生发现必须保留；托管发起仍需加载唯一 connect-bot 入口。
- 必须取得后端启动、原生身份、实际接入及所选记录恢复证据。启动 argv 或独立 dock 通过不能代替配对链路通过。
- 原有失败/降级分支继续执行，记录实际 HTTP 结果、进程清理和每个选中场景的结论。

## V2：herdr-bot 后端 workflow 用例与依赖过时

### 已知现象

此前 `workflow_dispatch` 广泛检查有九个用例失败，已记录的类型包括缺失发布 Map、旧 `input_id` 格式、旧 `group` 预期。身份改造相关的另三个失败已修正并定向通过，不应与这九项混算。

现有汇总未列出九项完整用例名及一一对应原因。实施时从保留日志恢复明细；日志不可用时，仅运行相关目标取得当前明细，不能凭分类推造九项清单。

### 修复方向

1. 为每个失败记录完整测试名、夹具/定义路径、实际失败阶段和当前契约。
2. 缺失 Map：确认是产品仍应发布的定义遗漏，还是测试不应再依赖已退役定义。前者修复发布来源，后者改为符合当前格式的测试自有定义；不要创建空 Map 只为满足文件存在检查。
3. 旧 `input_id`：沿当前输入引用模型更新夹具及直接调用方，保留对输入来源、跨节点引用和产物消费的实际断言，不做盲目全局字段替换。
4. 旧 `group`：先确认分组语义是否仍属产品契约。契约已变则更新行为断言；纯文案或实现细节断言应移除，不机械重钉新字符串。
5. 对每个修复后的用例确认已进入其原本要验证的业务阶段，记录最终结果；若暴露产品错误，修复根因而不是继续调整预期。

### 约束与通过条件

- 这些是 `backend/tests/workflow/` 的 Rust 测试，不是 tester 黑盒脚本，也不是 `herdr-bot/scripts/` 中的测试脚本。
- 不跳过、忽略或缩窄失败用例的业务断言，不用宽松 Schema 或兼容旧输入掩盖数据错误。
- 保留 Run/node/execution 隔离、角色归属、审批、报告与真实文件消费语义。
- Agent 业务请求使用合法 Chat 凭据；不能让认证失败掩盖应验证的角色或业务失败。
- 最终逐项列明九个用例的处理及检查结果，未通过的用例不可被其他身份专项通过覆盖。

## V3：toolkit 角色输入测试的 Bot 夹具过时

### 已知现象

`role-input-boundaries.test.ts` 加载的 Bot 数据包含当前格式不接受的 `plan_guide` 字段，准备阶段失败，尚未执行角色输入边界断言。

已知过时的是测试使用的数据；不能据此声称角色运行代码仍采用旧 Bot 格式。

### 修复方向

1. 追踪夹具来源及其共享消费者，确认是测试内嵌数据、文件，还是部署副本。
2. 对照当前 Bot 格式与输入构造逻辑，迁移夹具。先确定 `plan_guide` 的旧内容在现行语义中应保留在哪里或已被正式取消，不能只删字段而丢掉原测试要保护的边界。
3. 同步直接受影响调用方，保留对用户输入、角色固定说明、执行上下文及不得混入内容的断言。
4. 运行该测试文件及受影响共享夹具调用方的定向测试；如修改类型或接口，再执行项目规定的静态检查。

### 约束与通过条件

- 不给产品添加 `plan_guide` 旧格式兼容，不绕过 Bot 校验。
- 不把准备成功或“没有抛错”当成角色输入验证通过。
- 必须执行原测试针对输入内容和边界的断言；若新格式暴露角色代码错误，应修复角色代码。
- 这是 `my-agent-toolkit` 的测试，不属于 bot 后端或 tester。

## V4：herdr-bot workflow 文档引用检查失败

### 已知现象

`node scripts/check-workflow-docs.mjs` 报告缺失 Map 链接、历史 `.scratch` 依赖等问题。尚未逐条完成归类。

### 修复方向

1. 列明失败引用、引用所在文档、目标路径及其是否仍是当前契约。
2. 当前产品文档应引用存在且维护的定义或文档；退休内容要明确撤销或替换引用，不能创建空文件充数。
3. 历史 `.scratch` 材料与正式文档分开处理。确需保留的设计依据迁入已批准的长期文档位置并更新引用；不默认把本机临时草稿变成发布依赖。
4. 仅当证据表明检查器本身错误时修改检查规则，不通过目录级豁免、忽略错误或降低退出码让检查变绿。

### 约束与通过条件

- 不批量删除历史材料或未经核对的设计结论。
- 修复后运行 `node scripts/check-workflow-docs.mjs`，报告剩余错误，不把仅检查本文链接的结果当作仓库文档检查通过。

## 共用实施约束

### 契约与范围

- 实施前阅读各仓库适用规则；bot 验证须遵守 [测试指引](../../docs/agents/testing.md)。领域含义遵循 [术语表](../../GLOSSARY.md) 和 ADR 0021。
- 持久 Chat ID 不等于原生 session ID，也不等于接入资格。原生切换不改变当前 Chat/token；手动 off/on 创建新 Chat；历史 Resume 沿用选择的 Chat 并获得新 token。
- 同一 Chat 登记未清除前阻止 Resume，包括离线保留阶段；离线暂停业务权限。有效 token 不能替代 chief claim 或 Run/execution 归属。
- 保留显式原生记录选择，不按“最新分支”猜测 Resume/Retro 对象。
- 不恢复原生 ID 授权，不新增持久化进程账本或全局扫描，不加兼容层、自动重试或假成功兜底。
- 测试设施问题与产品问题分开记录，但两者均需处理到相关真实行为可验证；不得预先认定所有失败只需改测试。
- 保留用户和其他工作的修改；各仓库修改按文件范围隔离，共享 helper 由单一负责人整合。

### 安全与隔离

- 不操作用户真实历史、Task、Map、Bot、Run/chief 数据，不再次运行真实迁移。测试资源使用独占临时目录。
- 不读取用户认证、调用真实付费模型或占用用户已有宿主会话。原生测试只使用明确选择的已安装宿主、隔离配置和受控本地 provider。
- 关机测试使用安全关机壳，不授权实际关机。
- token 仅用于认证，不进入日志、截图、SSE、模型输入或持久历史。证据记录只保留无秘密的结果。
- 按当前 worktree 构建被测程序，使用明确的绝对路径和场景要求的独占 `CARGO_TARGET_DIR`，不得误用旧默认二进制。Windows 上运行安全壳副本时记录其来源，避免占用正在重编译的文件。
- 清理只针对本次创建的进程、目录和资源；失败也记录 `cleanupErrors`，不得终止用户进程。

### 验证与交付

- 不为确认已报告失败而盲目重跑；先用既有证据定位。只有缺少关键失败信息时才做一次最小复现。
- 完成一组相互依赖的编辑后再运行覆盖该组行为及直接调用方的最小检查；失败修正后重跑对应检查。避免无关全套与耗时矩阵。
- 新增回归测试仅用于真实消费者可见的风险；不得只测试源文本、调用接线或“不抛异常”。
- 原生链路用原生事件和实际所选记录证明；UI 用实际页面证明；受控 provider 不证明真实模型业务判断。
- 结果按用例/场景列明通过、失败、未运行、阻断原因及证据位置。任何一项替代检查都不能冒充原场景通过。
- 验收器自测通过与产品配对验收通过分开记录。文档检查通过与运行行为正确分开记录。
- 交付包含修改文件、根因、契约依据、最后一次编辑后的检查命令及结果、剩余风险。产品行为有修复时同步相关文档。

## 建议顺序与完成边界

1. 恢复已有日志中的精确失败清单和配置来源，确定实际修改点。
2. V1、V2、V3 可在共享依赖明确后按仓库并行；V4 涉及的 Map 若与 V2 共用，应先确定定义所有者，避免重复修补。
3. 先完成最小设施/夹具自测，再执行此前被阻断的产品行为测试。
4. 补验实际历史页面与一次 OMP 回退编辑后 Resume，确认原生 ID 改变但 Chat 接入连续、所选记录正确。
5. 汇总四项结果与仍未验证的组合；不将完成文档或完成某一层检查标为全部修复。

完整性能基线、完整真实模型矩阵与跨供应商独立审阅此前未完成，属于覆盖缺口，不是上述四项已确认缺陷。本文不自动授权部署、真实数据重置、额外基础设施配置或全量昂贵验收。

## V2 测试修复范围（2026-11-28）

按用户要求，本轮只更新测试与夹具，不修改业务代码或正式定义，不恢复废弃 Map。原始问题记录保留在上文。

恢复的失败清单为以下九项。退役流程改用 `fixtures/workflow-presets/` 和 `fixtures/workflow-create-migration/` 下的测试自有现行格式定义，不读取运行数据或 backup；历史 `fixtures/rust-create-migration/before.json` 保持原样。

| 原失败用例 | 修复后的验证职责 |
| --- | --- |
| `create_bot_wrapper::create_bot_wrapper_publishes_complete_direct_material_interface` | 改名 `create_bot_wrapper_round_trips_complete_direct_material_interface`；通过 HTTP 保存和读回十节点图，保留直接 baseline、四路编写与优化、五份保存输入及可选材料预检。 |
| `outer_create::outer_create_publishes_task_then_wrapper_without_changing_legacy_entries` | 改名 `outer_create_round_trips_task_then_wrapper_handoffs`；保留 Task、包装子 Map、最终优化的显式文件交接和不可读材料拒绝，不再要求退役入口发布。 |
| `revise_bot_guides::revise_bot_guides_publishes_four_independent_field_bindings` | 改名 `revise_bot_guides_round_trips_four_independent_field_bindings`；保留四路独立人工批准、共同 baseline 和最终保存绑定。 |
| `create_migration::create_migration_runs_shipped_map_and_preserves_revision_and_history` | 改名 `create_migration_runs_fixture_map_and_preserves_revision_and_history`；测试自有图运行真实 Bun 脚本，核对文件消费、revision、显式完成、无关定义与 Run 历史字节，以及 V2 独立性。 |
| `create_migration::create_migration_rejects_missing_and_malformed_explicit_materials` | 保留缺字段、错误格式、缺保存绑定三类拒绝，验证无写入、revision 不变和无关历史不变。脚本节点采用 `auto_approved:true`、`auto_close:false`。 |
| `create_migration::published_approval_responsibilities_round_trip_every_shipped_node` | 按当前五张正式 Map 的完整文件集合检查全部节点批准模式与结束节点职责，不将已废弃四图恢复发布。 |
| `create_migration::published_producers_do_not_require_v1_credentials_or_report_approval` | 改名 `published_script_producer_reports_before_approval_and_delivers_request_to_child`；用实际角色拒绝、批准前报告持久化、完成门槛及子 Run 读取 request 替代旧提示词字符串断言。 |
| `file_consumption::input_driven_zone_requires_its_file_binding_before_launching_a_batch` | Run 文件引用改为 `run_file_ref`；动态 zone 自身的 `input_id` 保持，继续验证缺绑定时整个批次不启动。 |
| `selected_flow::selected_flow_publishes_approved_graph_and_shared_knowledge_without_starting_work` | 按现行自举分组契约，将入口及内部 Bot 都断言为 `meta-bot`；保留发布图、Task、公开输出边界及无启动副作用断言。 |

定向验证入口覆盖上述用例及同模块调用方，不代表全仓或原生验收通过：

```sh
CARGO_TARGET_DIR='E:/Developer/myhub/herdr-bot/backend/target' cargo test --manifest-path backend/Cargo.toml --test workflow_dispatch -- create_bot_wrapper:: outer_create:: revise_bot_guides:: create_migration:: file_consumption:: selected_flow::
```

V1、V3、V4 和真实原生链路不在本轮修复范围。

## V4 文档清理（2026-11-28）

按用户确认的 DRY 清理范围，删除退役流程说明 `docs/create-bot-wrapper.md`、`docs/revise-bot-guides.md` 和专项迁移指引 `docs/agents/workflow-migration.md`。正式使用说明、运行协议、材料说明与测试指引同步移除这些依赖；测试指引保留通用安全约束和当前定向入口，退役流程不再作为发布能力介绍。未修改产品、测试代码、正式定义或历史夹具。

原迁移清单和交付报告原样移至 `evidence/v4-docs-archive/docs/`，文件名分别为 `workflow-migration-inventory.md` 和 `bot-map-contract-refactor-delivery.md`。它们是历史快照，不是当前操作指引；其中相对路径按原 `docs/` 位置理解，临时日志链接不保证可恢复，不再作为正式文档依赖。

历史报告中的用户迁移完成确认、真实模型验收、跨仓联调、现场切换及清理缺口仍需按对应票据和后续证据核对；本次归档不将它们改为完成，也不授权再次执行旧切换步骤。当前 Chat 迁移事实以上文专门记录为准。

本次文档检查入口为 `node scripts/check-workflow-docs.mjs`，结果以本轮执行输出为准。
