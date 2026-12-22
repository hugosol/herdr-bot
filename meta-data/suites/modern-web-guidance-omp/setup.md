# 配置 Modern Web Guidance（OMP）

启动 Pi-Argonauts 后，在本机配置文件中替换下列键的 `/*unset*/`，然后重启服务。其他 Suite 已填的共享键无需再填。

| 配置键 | 填写目标 | 示例 |
| --- | --- | --- |
| `features.suite.mcp.codebase_memory_mcp` | [codebase-memory-mcp 发布包](https://github.com/DeusData/codebase-memory-mcp/releases) 中包含 `codebase-memory-mcp.exe` 的目录 | `D:/tools/codebase-memory-mcp` |
| `features.suite.lsp.typescript_language_server` | [TypeScript Language Server](https://github.com/typescript-language-server/typescript-language-server) 的启动文件 | `D:/tools/lsp/node_modules/.bin/typescript-language-server.cmd` |
| `features.suite.repositories.modern_web_guidance` | 包含 `dist/skills-cli/skills/modern-web-guidance` 的目录 | `D:/projects/modern-web-guidance` |

## 准备 Modern Web Guidance 技能

本包按源码仓库的构建布局加载技能。选择一种方式即可。

- **使用成品**。将 [GoogleChrome/modern-web-guidance](https://github.com/GoogleChrome/modern-web-guidance) 的完整仓库放到示例目录下的 `dist/skills-cli`。配置填 `D:/projects/modern-web-guidance`，不要填 `dist/skills-cli`。
- **从源码生成**。获取 [GoogleChrome/modern-web-guidance-src](https://github.com/GoogleChrome/modern-web-guidance-src)。使用 Node.js 22.18 或更高版本和仓库 `package.json` 指定的 pnpm。在源码根目录依次执行 `pnpm install --frozen-lockfile` 和 `pnpm run build`。配置填源码根目录。

两种方式都应能在所填目录下找到 `dist/skills-cli/skills/modern-web-guidance/SKILL.md`。

## 准备依赖

- 下载 Windows x64 的 `codebase-memory-mcp-ui-windows-amd64.zip` 并解压。`mcp.json` 传入 `--ui=true --port=9749`，选带 UI 的版本。
- 在示例目录 `D:/tools/lsp` 中安装语言服务器和 [TypeScript](https://github.com/microsoft/TypeScript)。执行 `npm install typescript-language-server typescript@6`。npm 会在 `node_modules/.bin` 下生成对应的 `.cmd` 文件。`lsp.json` 已传入 `--stdio`。

## 检查依赖

确认后，环境检测执行 `typescript-language-server --version`。其余工具只检查入口，不启动服务。
