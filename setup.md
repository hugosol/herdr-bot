# 首次启动与本机设置

源码版和发布版首次启动时，都在 `pi-argonauts.toml` 旁生成 `config.toml`。自定义部署以主配置中的 `local_file` 为准。启动后打开 `http://127.0.0.1:18787`。

**已有部署先停服备份**。若使用 `config.local.toml`，将它重命名为 `config.toml`。若两个文件都存在，先核对并合并设置，不要覆盖。服务不读取旧文件名，也不自动转换旧声明和入口覆盖。启动新版前，按源码版 `docs/usage.md` 的“升级前检查”或发布版 `GETTING-STARTED.md` 的“升级并保留数据”离线迁移保留的旧文件。

## 准备对话目录

不填以下三个目录也可以打开主界面。**Config** 中的星号表示「启动必需」。默认标记 Node.js、Pi 和 toolkit，不标记 OMP。Pi 的程序入口和数据目录共用一个标记，检查结果分开显示。toolkit 只有配置，不列入「依赖清单」。星号不会触发检查。实际原因见「阻止正常启动」。

按需替换本机文件中已有的 `/*unset*/`，不要重复添加表或键。终端对话需要 `toolkit` 和对应 Harness 的目录。示例路径请换成实际安装位置。

```toml
[core.agent]
toolkit = 'D:/Tools/pi-pidgin'

[core.agent.harnesses]
omp = 'D:/Agents/omp/agent'
pi = 'D:/Agents/pi/agent'
```

`toolkit` 指向 pi-pidgin 根目录，`omp` 和 `pi` 指向各自的原生数据目录。`core.agent.pi-durable.auth_file` 默认从 Pi 目录派生为 `${core.agent.harnesses.pi}/auth.json`。只填写路径，不要把凭据内容放进 TOML。

保存后重启，再看 **Config**。启动只补缺，不覆盖已填值。相对路径以填写它的配置文件所在目录为基准。要改端口、宿主或数据目录，在本机文件覆盖 `pi-argonauts.toml` 中对应的键。提示词使用的 `core.values.api_url` 随实际监听地址变化，无需填写。

## 检查环境

`core` 表示内置能力的依赖，不表示启动时必须安装。正常启动需要 Node.js。`hc` 只用于 Herdr App 托管，使用 Direct 或 Herdr TUI 时无需安装它。

在本机打开 **Config**。「依赖清单」按图例区分「用命令验证」和「仅检查入口」。找到入口不能证明程序能运行。查看清单不会执行命令，点击「检查依赖」才开始检查。请核对第三方程序和参数再确认。安装工具后可复检；修改声明、配置或服务的 PATH 后请重启。探测结果只保留在本次服务运行期间。

### 手动指定程序

默认从服务的 `PATH` 查找 `node`。要改用其他程序，在 `config.toml` 中手动添加以下两种写法之一。已有该表时直接修改，不要重复添加。

指定文件：

```toml
[environment.core.node.executable]
type = 'file'
entry = 'D:/Tools/nodejs/node-lts.exe'
```

或按命令名查找：

```toml
[environment.core.node.executable]
type = 'command'
command = 'node-dev'
```

其他带程序入口的依赖也可在 `[environment.<依赖键>.executable]` 中覆盖。只写 `type` 和对应的 `entry` 或 `command`。切换时整对替换，不保留另一种字段。文件名和命令名不用与依赖键相同。检查参数仍由 `setup.toml` 声明。服务不会自动写入入口覆盖，指定无效时也不会回退到默认程序。要恢复默认值，删除该覆盖表及其内容并重启。

正常启动时后端会单独运行 Node.js。找不到程序、无法启动或缺少原生 TypeScript 支持时，若页面可用，只能访问 **Config**。这项检查与手动「检查依赖」无关。

## 按需启用功能

不用的功能保留 `/*unset*/`。空字符串不等于未设置。修改后重启。

| 配置键 | 填写内容 |
| --- | --- |
| `core.operations.streaming` | 仅填写可信的 streaming 项目目录。启动与停止按钮分别执行其中的 `start-all.bat` 和 `shutdown-all.bat`。 |
| `core.roots.dock_parent` | 新建 Dock 的父目录，必须已经存在。浏览和登记已有 Dock 不需要它。 |
| `core.agent.pi-durable.native_workflow.module` | 使用原生 chief 或 Map 时，在 pi-pidgin 运行 `bun run build:native-workflow -- --outfile D:/Tools/native/durable-workflow.mjs`，填入产物的完整路径。 |
| `core.server.proxy` | 不用代理就保留占位符。使用时填写带端口、无凭据的代理地址，例如 `http://127.0.0.1:10808`。pi-durable 只支持 HTTP 代理。 |

各 Suite 所需的工具、路径及安装说明见对应包的 `setup.md`。启动不会安装工具，也不会批量执行声明中的探测命令。
