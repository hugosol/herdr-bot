# 配置 Browse 浏览器自动化（Pi）

启动 Pi-Argonauts 后，在本机配置文件中替换下列键的 `/*unset*/`，然后重启服务。其他 Suite 已填的共享键无需再填。

| 配置键 | 填写目标 | 示例 |
| --- | --- | --- |
| `features.suite.mcp.browse` | `@opencode/browse` 安装目录中直接包含 `browse.exe` 的目录 | `D:/tools/browse-windows-x64/bin` |

## 准备浏览器和 MCP

[anomalyco/browse](https://github.com/anomalyco/browse) 提供 Windows x64 成品，无需编译 Rust。使用 Node.js 22 或更高版本，运行 `npx @opencode/browse install --agent none`。按提示为 Chromium 系浏览器安装并配对扩展。Suite 已声明 MCP，无需向其他客户端写入配置。

检查安装目录中的 `browse.exe`。使用 npm 平台包 `@opencode/browse-windows-x64` 时，文件位于包内的 `bin` 目录。填直接包含 `browse.exe` 的目录，不要填 npm 的 `browse.cmd`。本包执行 `browse.exe mcp --tools plain`。

## 检查依赖

环境检测只检查 `browse.exe` 入口，不验证浏览器扩展是否已配对。
