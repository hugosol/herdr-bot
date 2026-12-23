# 共享文件 → 双消费者 → 业务汇总的真实验收

> 本页保留旧版真实宿主验收的 P23、P24 和通知取证方法。旧 manager 工具、运行记录布局和命令不是当前执行入口。现行 [pi-durable 交接规则](../meta-data/docs/workflow-runtime.md#统一文件交接约定)仍要求核对消费者实际读取的文件与内容。

按[测试指引](agents/testing.md)设置 `$TESTER`、`$BOT`，并遵守通用隔离和取证规则。

本场景覆盖文件交接协议的 P23/P24：真实 Herdr、Pi 原生 Agent、实际模型和两个参与 worktree。受控 HTTP 回归、已有旧版 A/B→C 示例、准备好的文件或最终 completed 状态都不能替代本场景。角色工具与门禁另见[测试指引](agents/testing.md#文件交接真实角色自动验收)；本入口复用其隔离部署和真实模型传输，不复制旧例中“manager 默认读材料验收”的职责。

## 入口与依赖

从参与的 Pi-Argonauts worktree 执行。先按测试指引安装依赖、构建该 worktree 前端静态资源和后端。不同源码副本必须使用独立 `CARGO_TARGET_DIR`，不可传入其他 checkout 的旧可执行文件。toolkit 必须指向参与 worktree 的绝对根；其实际角色入口及配置会复制到本次专用部署，而不是修改用户配置。

```powershell
$TOOLKIT_WT = 'D:/worktrees/toolkit'
$ISOLATED_PATHS = 'D:/acceptance/fan-in-paths.toml'
$env:CARGO_TARGET_DIR = Join-Path $BOT 'backend/target'
Set-Location $BOT
cargo build --manifest-path backend/Cargo.toml --bin pi-argonauts --bin herdr-fixture --example safe_shutdown_shell
python "$TESTER/run.py" --pi-argonauts-worktree "$BOT" test-workflow-file-handoff `
  --backend (Join-Path $env:CARGO_TARGET_DIR 'debug/pi-argonauts.exe') `
  --toolkit $TOOLKIT_WT --scenario fan-in --paths-file $ISOLATED_PATHS
```

`--paths-file` 必须是专用依赖根 TOML，不是用户业务或 agent 全局配置。所需根为 `herdr`、`pi_package`、`pi_agent`（只读加载 `extensions/herdr-agent-state.ts`）和 `workflow_model`（专用 `model.json`）。模型声明、命名凭据环境变量、可选 `--model-config` 以及公开 `completion` 薄传输的完整格式见上述测试指引。使用薄传输时将示例的 `--scenario roles` 改为 `--scenario fan-in`；真实模型自行选择工具，传输不替它决定读取、计算、登记或派发。该方式不宣称原生 OpenAI provider wire 合规，也不将 Pi 的真实模型结果外推为 OMP。

入口自动执行 OMP／Pi 的 report 参数与持久化 dock。受控 dock 不计作真实业务模型证据。独立观察窗口默认 300 秒（`--timeout 1..900`），不重试业务或模型决定；超时、错误选择、缺依赖或清理失败均非零。

验证项目当前的 `fan-in` 驱动仍要求 report 而未纳入 `approve`，原生调用检查也排除了 `approve`。保留上面的复跑命令；在驱动按下列批准判据取证前，不用其结果认证当前完整契约，也不使用直接 HTTP 批准补格。

## 固定字节和 Map

启动前固定两组可区分的字面输入及预期。全部是无 BOM UTF-8、LF，末尾 LF 必需；`\n` 表示一个 LF。预期只供验收器使用，不从实际文件、模型报告或被测解析逻辑重算，也不作为消费者初始化的答案。

| Run | 外部种子 → source 登记文件 | left 独立结果 | right 独立结果 | summary 最终文件 |
| --- | --- | --- | --- | --- |
| 0 | `item=amber-widget\nunits=7\nunit_price=6\nfee_per_unit=5\n` | `item=amber-widget\nsubtotal=42\n` | `item=amber-widget\nfee=35\n` | `item=amber-widget\nsubtotal=42\nfee=35\ntotal=77\n` |
| 1 | `item=violet-gear\nunits=9\nunit_price=4\nfee_per_unit=3\n` | `item=violet-gear\nsubtotal=36\n` | `item=violet-gear\nfee=27\n` | `item=violet-gear\nsubtotal=36\nfee=27\ntotal=63\n` |

两份 Map 均在任一 Run 启动之前保存：

- 在 `variables` 中声明 `seed`、`shared_source`、`subtotal_file`、`fee_file` 和 `total_file`。公开输入 `seed` 是必需的文件输入，指向同名变量。公开输出为 `{"total":"total_file"}`。
- `source` 无依赖，使用 `"inputs":{"seed":"seed"}` 和 `"outputs":{"result":"shared_source"}`。真实 Agent 读取验收方的外部种子，新建业务文件并用 `report` 报告本地 `result`。管理者确认完成后，两个消费者才可取得该文件。
- `left`、`right` 均设置 `"blocked_by":["source"]` 和 `"inputs":{"shared":"shared_source"}`。两者收到同一地址，不收到正文或答案。`left` 算出 `subtotal=units*unit_price`，`right` 算出 `fee=units*fee_per_unit`。两者分别把本地成果 `result` 映射到 `subtotal_file` 和 `fee_file`，报告两个独立的文件。
- `summary` 依赖 `left`、`right`，设置 `"inputs":{"left":"subtotal_file","right":"fee_file"}` 和 `"outputs":{"result":"total_file"}`。真实 Agent 读取这两份文件，核对 item，计算总和并写最终文件。`finish` 返回 `total`，管理者不重填地址。
- `source`、`left`、`right` 和 `summary` 完成成果后，各自调用实际原生 `approve`，再发送成果 `report`。批准遵守当前 execution 冻结的模式；人工模式用真实原生确认。报告可先用于进度，但 `true` 不代替批准。逐节点留存原生批准回执、公开批准来源、当前 execution 的最新 `true` 报告和约定输出登记。
- manager 只用真实 `run`／`collect` 编排。显式 dispatch source；批准、最新 `true` 报告和约定交付均成立后显式 complete。再 dispatch left／right、分别 complete；最后 dispatch summary，满足门禁后 complete 并显式 finish。manager 不默认读正文。验收器不代发批准、报告、complete 或 dispatch，也不改运行记录。

## 目录和隔离

入口为一次执行创建独占 Temp 根；隔离 HOME/USERPROFILE、APPDATA、LOCALAPPDATA、XDG、Pi 存储、命名 Herdr server、后端持久目录和实际角色部署。后端只绑定动态数值回环地址，关闭 mDNS，不操作用户 Agent、Run、业务文件或真实关机。

manager Dock、source/left/right/summary 四个 node Dock 互不相同；每组业务产物位于 `business/0` 或 `business/1`，均在所有 Dock 外。文件直接登记外部原地址，消费者原生读取这个地址，不复制或移动到 Dock。两个 Run 的中间资料指引为 manager Dock 下各自的 `.manager-dock/.workflow/<Run ID>`，从实际初始化观察其区别；它只是位置指引，不要求预分配目录、输出文件或强制业务落盘位置。

取得端口后持续消费 Herdr 和后端进程 stdout/stderr。正常或失败均停止并确认本次拥有的 server/进程；原始错误与清理错误分别保留。凭据配置退出时移除，不把密钥写入证据。临时证据保留供核对，不删除用户资源。

## 通过判据与证据

stdout 返回 `passed` 和 `evidence.json` 路径。失败仍保存已获得的真实证据，不能把准备完成写成通过。证据分别关联：

- **P23**：`runs[].nativeHistories` 的真实 Session、Run、execution 关联；`reads` 中以 toolCall ID 配对的原生 `read` 参数与成功 toolResult；两个消费者必须读取同一源地址，summary 必须读取两份独立结果。`files` 保留全部实际原始字节的 hex 和 SHA-256，逐字节比对固定预期。只有最终文件正确但缺任一实际读取，仍失败。
- **P24**：`runs[].docks` 和原生会话头的真实 cwd；Run 各自的 `materials` 指引；report HTTP 中原始外部地址、消费者初始化与原生读取地址一致；检查 Dock 中没有同名业务产物。两个 Run 的输入与预期不同，避免把旧 Run 的文件冒充本次结果。
- **职责及可归因性**：保存运行前 Map/hash、所有验收方协调输入、参与源码 revision/status/diff、锁文件与后端哈希、依赖版本、实际模型请求／响应、原生历史、逐 execution 的 approve 回执与公开批准来源、report 及命名输出登记、manager complete／dispatch／finish 请求和时序、只读运行记录副本。manager 原生轨迹只能含 run/collect；complete 的响应仍显示下游 pending，再有后续显式 dispatch，排除框架暗中派发。

常规检查须分别在两个参与源码根执行并记录命令、退出码和范围：

```powershell
# pi-argonauts，使用该 worktree 独立 CARGO_TARGET_DIR
Set-Location $BOT
cargo test --manifest-path backend/Cargo.toml --test workflow_dispatch -- --nocapture
node scripts/test-backend.mjs
npm --prefix frontend test
# 验证项目的缺依赖回归，不代表真实业务通过
$env:PI_ARGONAUTS_WORKTREE = $BOT
$env:WORKFLOW_HANDOFF_TOOLKIT = $TOOLKIT_WT
python "$TESTER/scripts/test-workflow-file-handoff.test.py"

# toolkit，显式指定产品安全壳及只读元数据
Set-Location $TOOLKIT_WT
$env:PI_ARGONAUTS_REPO = $BOT
$env:PI_ARGONAUTS_BINARY = Join-Path $env:CARGO_TARGET_DIR 'debug/examples/safe_shutdown_shell.exe'
$env:PI_ARGONAUTS_METADATA = Join-Path $BOT 'meta-data/task-options.toml'
bun test tests/workflow-agent
bun test tests/harness-dock/node-report-contract.test.ts tests/harness-dock/node-report.test.ts tests/harness-dock/manager-state-actions.test.ts tests/harness-dock/role-guidance-rehearsal.test.ts
bun run typecheck
# 修改 toolkit 源码/夹具/依赖/环境时还需其最终集成入口
bun run test
```

共享源码不边改边验收；重型检查按仓库测试规范协调独占窗口并顺序执行。既有结果只有对应源码、夹具、依赖和环境完全未变才可复用，不能借用另一 checkout 的结果。P23/P24 的真实读取、业务字节、隔离及两仓规定检查必须齐全才算本场景通过；缺少任一真实依赖或不能证明隔离，明确记录失败/阻塞，不以全局套件或旧场景成功顶替。

## 三个真实通知现场（P34.01）

历史工作流契约中的 P34.01 仍要求分别观察 manager 工作中、空闲和 collect 等待三个通知现场；本次 `fan-in` 自动入口不安排这三个现场，不能把其通过当作该历史覆盖完成。需要验证时，在独占真实部署中由专用业务 node 分阶段报告，通过已记录的外部协调文件分别释放报告；每个现场都关联报告 ID、报告保存回执、Herdr 输入提交结果、manager 原生实际收到的输入和独立 collect 结果。验收方的每次继续指示和释放均留证，不能根据最终模型动作反推已读、顺序或打断。通知只承诺输入提交阶段；详见[节点报告与独立通知](../meta-data/docs/workflow-runtime.md#节点报告与独立通知)。manager 仍不默认读取业务正文。

## 显式交接、产物与活动顺序（P62.01/P63.01）

历史 P62.01 的核心观察是业务汇总 node 实际读双材料且字节符合事先独立预期；本次新登记协议的证据必须使用上文 P23 的原生读取、当前 execution 登记及原始字节，不能引用旧运行冒充。P63.01 中“交接后仍可收尾”的活动重叠另需带时间戳的实际活动证据：由前置业务 node 报告后在外部 gate 等待，再观察 manager complete → 显式 dispatch 下游 → 下游实际活动，最后释放前置收尾。不能把 running 状态当作进程仍活动，不能由验收器替 manager 派发。本次自动场景只观察显式 complete/dispatch/finish，不声称已覆盖这种收尾重叠；原有契约不因此放宽。

## H1 交接与证据完整性

H1 是用户对真实汇合推进、三类通知及全部干预的最终使用判断，不由脚本 `passed` 代替。向用户提供真实原生历史、业务材料字节、通知现场和所有人工/协调输入，并明确哪些现场未执行。P23/P24 自动通过不能被报告为 P34/P63 的额外现场通过或用户 H1 已认可；用户判断也不能替代缺失的真实读取、隔离或两仓检查。
