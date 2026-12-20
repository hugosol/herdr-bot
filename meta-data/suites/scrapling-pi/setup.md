# 配置 Scrapling（Pi）

启动 herdr-bot 后，在本机配置文件中替换下列键的 `/*unset*/`，然后重启服务。其他 Suite 已填的共享键无需再填。

| 配置键 | 填写目标 | 示例 |
| --- | --- | --- |
| `features.suite.extensions.pi_extensions` | [pi-web-access](https://github.com/nicobailon/pi-web-access) 的父目录，包含 `pi-web-access/index.ts` | `D:/tools/pi-extensions` |
| `features.roots.myhub` | “GitHub Trending 推荐”用来比对已下载项目的本地仓库父目录 | `D:/projects/github` |
| `features.server.proxy` | “GitHub Trending 推荐”使用的代理地址，不含凭据、路径或查询参数 | `http://127.0.0.1:10808` |

## 安装 Scrapling MCP

使用 [uv](https://github.com/astral-sh/uv) 安装 [D4Vinci/Scrapling](https://github.com/D4Vinci/Scrapling) 的 AI 扩展和浏览器依赖。不要另外安装同名的第三方 `scrapling-mcp` 包。

```powershell
uv tool install "scrapling[ai]"
scrapling install
Get-Command scrapling-mcp
```

如果找不到命令，将 `uv tool dir --bin` 输出的目录加入服务进程的 `PATH`。重启服务使新环境生效。

`features.roots.myhub` 和 `features.server.proxy` 是本机设置，不需要下载或构建。代理由多个功能共用，启用 pi-durable 时请用 HTTP 代理。

## 准备依赖

将仓库放到 `features.suite.extensions.pi_extensions` 下，目录名保留为 `pi-web-access`。在 `pi-web-access` 根目录使用 Node.js 22.19 或更高版本执行 `npm ci`。本包直接加载 `index.ts`，无需构建 `dist`。只用 `pi install` 全局安装不会自动填好这个路径。

## 检查依赖

环境检测默认在 `PATH` 中查找 `scrapling-mcp`，不启动 MCP 服务或浏览器。
