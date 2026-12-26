# 配置 MengTo（OMP）

启动 Pi-Argonauts 后，在本机配置文件中替换下列键的 `/*unset*/`，然后重启服务。其他 Suite 已填的共享键无需再填。

| 配置键 | 填写目标 | 示例 |
| --- | --- | --- |
| `features.suite.repositories.mengto` | [MengTo/Skills](https://github.com/MengTo/Skills) 仓库根目录，包含 `agent-skills` | `D:/design/Skills` |
| `features.suite.skills.matt_pocock` | [mattpocock/skills](https://github.com/mattpocock/skills) 仓库根目录，包含 `skills/engineering` 和 `skills/productivity` | `D:/skills/matt-pocock` |
| `features.suite.mcp.codebase_memory_mcp` | [codebase-memory-mcp 发布包](https://github.com/DeusData/codebase-memory-mcp/releases) 中包含 `codebase-memory-mcp.exe` 的目录 | `D:/tools/codebase-memory-mcp` |
| `features.suite.lsp.typescript_language_server` | [TypeScript Language Server](https://github.com/typescript-language-server/typescript-language-server) 的启动文件 | `D:/tools/lsp/node_modules/.bin/typescript-language-server.cmd` |

## 准备技能

- 保留 MengTo 仓库的目录结构和配套资源。Suite 只引用该仓库的 `agent-skills/web-design` 和 `agent-skills/ui`。仓库根目录不要填成 `agent-skills`。
- 保留 `features.suite.skills.matt_pocock_skills` 的引用。它会在 `matt_pocock` 后追加 `/skills`。Suite 从该目录加载 `grill-with-docs`、`improve-codebase-architecture` 及其依赖 `grilling`、`domain-modeling`、`codebase-design`。

## 准备开发工具

- 将 `core.agent.toolkit` 指向 [hugosol/pi-babel](https://github.com/hugosol/pi-babel) 根目录，在该目录执行 `bun install --frozen-lockfile`。Suite 自动加载 `entrypoints/omp-auto/codebase-tools.ts`。
- 下载并解压 Windows x64 的 `codebase-memory-mcp-ui-windows-amd64.zip`。本包启用 UI，端口为 `9749`。
- 在示例目录 `D:/tools/lsp` 中执行 `npm install typescript-language-server typescript@6`。npm 会在 `node_modules/.bin` 下生成启动文件。
- 执行 `rustup component add rust-analyzer` 安装 [rust-analyzer](https://github.com/rust-lang/rust-analyzer)。默认从 `PATH` 查找它。

## 使用技能

用 OMP Task 选择 MengTo 并发起新 Chat。例如，输入 `/skill:project-scan-ui` 调用网页设计技能，或输入 `/skill:grill-with-docs` 讨论设计方案。
