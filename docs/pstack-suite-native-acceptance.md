# pstack Suite 跨仓原生验收

按[测试指引](agents/testing.md)设置 `$TESTER`、`$BOT`，并遵守通用隔离和取证规则。

在 Windows 上用实际安装的 Herdr TUI 和 OMP，从当前 Pi-Argonauts worktree 的公开 Task／Agent HTTP 发起和恢复。Runner 使用真实 OMP 原生交互及 Session 历史，受控模型只返回明确的本地工具调用，不替宿主执行工具，也不填写历史、状态或工具结果。它不使用用户 credential、既有会话或全局配置。不要同时运行其他占用已经配对的原生／全仓验收。

## 安装选择与构建

用 Bun 及 Python 3.11+。先将下列 PowerShell 变量中的所有路径改为本轮绝对路径，Cargo 目录必须是新建或空目录；证据目录不得存在。Windows TEMP 指向无需引号即可交给 Bun preload 的短路径（无空白），runner 在其下创建独占 Herdr、agent、Git 和发布副本；技能副本所在目录故意含空格。保留已安装宿主，不运行宿主安装、更新或修补。

```powershell
$Toolkit = 'C:/absolute/toolkit-worktree'
$Config = 'C:/absolute/pstack-owned-installations.json'
$Evidence = 'C:/absolute/pstack-new-evidence'
$env:CARGO_TARGET_DIR = 'C:/absolute/fresh-exclusive-pstack-cargo'
$Backend = Join-Path $env:CARGO_TARGET_DIR 'debug/pi-argonauts.exe'
$SafeShell = Join-Path $env:CARGO_TARGET_DIR 'debug/examples/safe_shutdown_shell.exe'

Set-Location "$BOT/frontend"
bun install --frozen-lockfile
Set-Location $BOT
npm --prefix frontend run build
cargo build --manifest-path backend/Cargo.toml --locked --bins --example safe_shutdown_shell --example recovery_herdr_proxy
Set-Location $Toolkit
bun install --frozen-lockfile
python "$TESTER/run.py" --pi-argonauts-worktree "$BOT" accept-pstack-suite `
  --toolkit-worktree $Toolkit `
  --backend $Backend --isolated-config $Config --cases all --evidence-dir $Evidence
```

逐项保留命令、退出码和未截断的原始输出。构建失败应停止专项，不用旧产物替代。`recovery_herdr_proxy` 是既有的透明 Herdr CLI 记录器；不启用故障注入，所有命令转发给声明的已安装 Herdr。实际业务 HTTP 只使用生产后端；此专项不会请求系统关机。

配置示例（版本只是示例，不是支持承诺）；所有路径显式选择，配置不含认证、生产网络地址或模型厂商凭据：

```json
{
  "authorization": "owned-local-mechanics-only",
  "herdr": "C:/absolute/installed/herdr.exe",
  "core": "C:/absolute/installed/hc.exe",
  "node": "C:/absolute/installed/node.exe",
  "bun": "C:/absolute/installed/bun.exe",
  "omp_cli": "C:/absolute/installed/omp.cmd",
  "omp_package": "C:/absolute/installed/node_modules/@oh-my-pi/pi-coding-agent",
  "omp_state_extension": "C:/absolute/owned-preparation/.omp/agent/extensions/herdr-omp-agent-state.ts",
  "versions": {"herdr":"0.9.5","core":"0.1.21","omp":"19.0.1"}
}
```

`omp.cmd` 必须指向声明的发布包，实际 OMP 进程使用所选的 Bun。Core 显式绑定并记录版本／哈希；本专项选 TUI，不能认证 App/core 的会话行为。使用与 Herdr 版本配套的官方 OMP 状态扩展：在独占准备目录设置 HOME／USERPROFILE、APPDATA、LOCALAPPDATA、`HERDR_CONFIG_PATH`，建好 `.omp/agent/extensions`（清除 `PI_CODING_AGENT_DIR`），再用实际安装的 `herdr integration install omp` 导出。只传该官方扩展文件，绝不复制用户的 `.omp`、模型目录或认证。Toolkit worktree 使用未进行过本机角色绑定的交付源码，缺失生成交付资源不会替你构建；仅 `role-lifecycle` 在 owned 发布副本上显式确认、生成。

## 两个仓库的独立检查

沿用上面两个 worktree、已建立的冻结依赖和同一次独占 Cargo 构建。分别保留每个命令、cwd、源码 revision／锁文件和相关源码哈希、版本、退出码、原始日志及产物身份；不要让一次后续绿覆盖较早的失败。

```powershell
Set-Location $BOT
node scripts/test-backend.mjs
npm --prefix frontend test
npm --prefix frontend run test:browser:build

Set-Location $Toolkit
$env:PI_ARGONAUTS_REPO = $BOT
$env:PI_ARGONAUTS_METADATA = Join-Path $BOT 'meta-data/task-options.toml'
$env:PI_ARGONAUTS_BINARY = $SafeShell
$env:OMP_BASELINE_RECORD_ROOT = 'C:/absolute/original-toolkit-checkout'
$env:HARNESS_ACCEPTANCE_EVIDENCE_DIR = 'C:/absolute/owned-toolkit-check-results'
bun run typecheck
bun run test:framework
bun run check:integrations
bun run test
```

Toolkit 的 dock 使用安全关机壳；原生专项的 `--backend` 使用生产后端。`OMP_BASELINE_RECORD_ROOT` 只定位基线依赖，不替换参与 worktree。工具版本、依赖及完整检查见 Toolkit 的 `docs/agents/testing.md` 和 `pstack-suite/README.md`。分别记录两个仓库的检查范围和结果，保留失败、过滤与未运行项。

## 离线交付包检查

用 Python 3.11+，将证据目录设为尚不存在的绝对路径：

```powershell
$Toolkit = 'C:/absolute/toolkit-worktree'
$NewPackageEvidence = 'C:/absolute/pstack-package-evidence-new'
python "$TESTER/run.py" --pi-argonauts-worktree "$BOT" check-pstack-delivery `
  --toolkit-worktree $Toolkit --evidence-dir $NewPackageEvidence
$env:PI_ARGONAUTS_WORKTREE = $BOT
python "$TESTER/scripts/check-pstack-delivery.test.py" $Toolkit
```

检查只读交付文件，不调用生成器、不联网、不启动宿主，也不读取用户配置。它对照 Toolkit 的发布清单、所有权账本和独立审查的 `delivery-closure.json` 检查文件、引用、来源及字节。结果写入 `summary.json`；外层 `tester-run.json` 只记录调用身份和退出码。`0` 表示包检查通过，`1` 表示包检查失败并保留明细，`2` 表示用法错误或无法创建新的证据目录。

包检查只记录当前 `pstack-grilling-suite-omp` 声明，不要求资源数量、路径或顺序固定。文件完整不证明规则执行、依赖已安装、角色已绑定、原生功能可用或模型质量。来源和许可由 Toolkit 的发布清单、许可证及 README 维护。将生成、内容审查、装配、原生机制和人工确认分别取证，不用任何一层补齐另一层的缺项。

## H1 与 H2 人工确认

- **H1（P16–P17）**。按 Toolkit `pstack-suite/README.md` 的 H1 步骤，在已安装的 OMP TUI 中观察模式标记随开关变化，并确认退出后以新进程恢复同一会话时保留所选状态。原生事件、模型请求和自动恢复证据不能替代操作者看到的界面。
- **H2（P38）**。由用户核对明确授权的自有测试仓库中的真实 forge 操作。预先明确仓库、命令、预期副作用和取证步骤。受控 forge 或本地 Git 结果不能代签，不接触生产仓库，也不从 Suite 或自动验收推导外部操作授权。

两项在用户确认前保持未验证。人工签收不补齐未执行的自动检查。

## 场景和证据

| `--cases` 场景 | 证据边界 |
| --- | --- |
| `resource-failure`（P46） | 创建真实历史，再移走已声明的入口。单独运行**检查配置**核对路径警告。公开发起及 Resume 仍向宿主传递可解析的路径。记录实际 Tab、加载结果、原生事件与请求。若 runner 仍要求启动前拒绝，记为未验证。 |
| `assembly`（P2/P3/P14） | 其他 Suite 先成功使用同名异源技能，pstack 发起／恢复检查原生最终可见目录、真实 `read` 原文件头及正文、项目指令、官方状态上报和固定 `/budget` 执行。已验证 ACL 的只读交付、前后快照、Herdr/Bun/Git 调用与声明上游的回环观察核对启动不构建、不拉取。不是文件或网络沙箱。 |
| `mode-resume-on`、`mode-resume-off`（P17） | 在两个独占宿主分别真实保存 on/off，公开 Resume 同一原生历史后独立读首轮请求及保存值、比较新旧提示贡献。不是 H1 人工签收。 |
| `source-base`（P20） | 通过 Suite 装配的主 Agent 与实际独立 cwd 的 native task 分别明确读取，核对技能原路径、相对配套资源和子历史，排除 cwd 诱饵或父对话继承。 |
| `role-lifecycle`（P24/P28/P31） | 无绑定实际进入 setup；停止 owned 会话后用原生命令目录及明确 `--confirm` 生成 A，重新公开发起并调用原生角色。再次停用、确认 B、发起且实际消费 B；通过 Herdr 发起其他 Suite 的原生默认模型作前后对照。 |

`--help` 列出参数。逗号分隔的子集只用于诊断，始终非零并清楚保留缺格状态。场景的 `summary.json` 中，`passed` 仅代表所有专项格通过，不表示仓库检查、H1/H2 或真实模型质量。外层 `run.py` 的 `tester-run.json` 记录所选产品根、验证代码身份和场景退出码，不判定覆盖。证据目录保留原生模型 wire、公开 HTTP 和构建页面正文、Herdr 请求、实际历史和输出；每格 `evidence.json` 给出独占短路径及所属程序退出记录。清理或取证失败不算通过。专项保留状态供复核，不访问既有会话；确认所属程序已退出后才删除本轮目录。
