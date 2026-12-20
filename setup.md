# 首次启动与本机设置

源码版和发布版首次启动时，都在 `herdr-bot.toml` 旁生成 `config.toml`。自定义部署以主配置中的 `local_file` 为准。启动后打开 `http://127.0.0.1:18787`。

**旧源码版升级**：如果原来使用 `config.local.toml`，请在停服期间备份并将它重命名为 `config.toml`，再启动新版。若两个文件都存在，先核对并合并本机设置，不要覆盖。服务不会自动读取旧文件名。

升级已有部署时，源码版见 `docs/usage.md` 的“升级前检查”，发布版见随包 `GETTING-STARTED.md` 的“升级并保留数据”。

## 进入正常模式

在 **Config** 查看待填项。在本机文件里替换以下三处 `/*unset*/`，不要重复追加已有表或键。示例路径请换成实际安装位置。

```toml
[core.chat]
toolkit = 'D:/Tools/pi-pidgin'

[core.chat.agents]
omp = 'D:/Agents/omp/agent'
pi = 'D:/Agents/pi/agent'
```

`toolkit` 指向 pi-pidgin 根目录，`omp` 和 `pi` 指向各自的 agent 目录。`core.chat.pi-durable.auth_file` 默认从 Pi 目录派生为 `${core.chat.agents.pi}/auth.json`。只填写路径，不要把凭据内容放进 TOML。

保存后重启，再看 **Config**。启动只补缺，不覆盖已填值。相对路径以填写它的配置文件所在目录为基准。要改端口、宿主或数据目录，在本机文件覆盖 `herdr-bot.toml` 中对应的键。提示词使用的 `core.values.api_url` 随实际监听地址变化，无需填写。

## 检查环境

在本机打开 **Config**，点击「检查依赖」。页面显示本次启动时的声明，查看不会执行命令。请核对第三方程序和参数再确认。安装工具后可复检；修改声明、配置或服务的 PATH 后请重启。探测结果只保留在本次服务运行期间。

默认按命令名查找程序。要指定 Node.js，删除旧的 `core.node` 或 `core.chat.pi-durable.node`，在本机文件填写：

```toml
[environment.core.node]
path = 'D:/Tools/nodejs/node.exe'
```

同样可以指定其他已声明依赖的同名程序。只能覆盖 `path`。指定的程序无效时不会改用 PATH 中的其他版本。找不到 Node.js 或缺少所需运行能力时只能访问 Config。

## 按需启用功能

不用的功能保留 `/*unset*/`。空字符串不等于未设置。修改后重启。

| 配置键 | 填写内容 |
| --- | --- |
| `features.operations.streaming` | 仅填写可信的 streaming 项目目录。启动与停止按钮分别执行其中的 `start-all.bat` 和 `shutdown-all.bat`。 |
| `features.roots.zone_parent` | 新建 Zone 的父目录，必须已经存在。浏览和登记已有 Zone 不需要它。 |
| `features.chat.pi-durable.native_workflow.module` | 使用原生 chief 或 Map 时，在 pi-pidgin 运行 `bun run build:native-workflow -- --outfile D:/Tools/native/durable-workflow.mjs`，填入产物的完整路径。 |
| `features.server.proxy` | 不用代理就保留占位符。使用时填写带端口、无凭据的代理地址，例如 `http://127.0.0.1:10808`。pi-durable 只支持 HTTP 代理。 |

各 Suite 所需的工具、路径及安装说明见对应包的 `setup.md`。启动不会安装工具，也不会执行配置中指定的脚本。
