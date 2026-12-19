# 配置 pstack（OMP）

启动 herdr-bot 后，在本机配置文件中替换下列键的 `/*unset*/`，然后重启服务。其他 Suite 已填的共享键无需再填。

| 配置键 | 填写目标 | 示例 |
| --- | --- | --- |
| `features.suite.skills.matt_pocock` | 包含 `skills/engineering` 和 `skills/productivity` 的目录 | `D:/skills/matt-pocock` |
| `features.suite.skills.wayfinder` | Wayfinder 仓库根目录，包含 `skills` | `D:/skills/oh-my-wayfinder` |
| `features.suite.mcp.codebase_memory_mcp` | 包含 `codebase-memory-mcp.exe` 的目录 | `D:/tools/codebase-memory-mcp` |
| `features.suite.lsp.jdtls` | Java 语言服务器的启动文件 | `D:/tools/jdtls/bin/jdtls.bat` |
| `features.suite.lsp.pyright` | Pyright 语言服务器的启动文件，不是 `pyright` 检查命令 | `D:/tools/lsp/node_modules/.bin/pyright-langserver.cmd` |
| `features.suite.lsp.typescript_language_server` | TypeScript 语言服务器的启动文件 | `D:/tools/lsp/node_modules/.bin/typescript-language-server.cmd` |
| `features.suite.dap.codelldb` | CodeLLDB 的 Windows x64 VSIX 解压根目录，包含 `extension/adapter/codelldb.exe` | `D:/tools/codelldb` |

保留 `features.suite.skills.matt_pocock_skills` 的引用。它会在 `matt_pocock` 后追加 `/skills`。
