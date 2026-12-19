# 配置 Impeccable（OMP）

启动 herdr-bot 后，在本机配置文件中替换下列键的 `/*unset*/`，然后重启服务。其他 Suite 已填的共享键无需再填。

| 配置键 | 填写目标 | 示例 |
| --- | --- | --- |
| `features.suite.skills.ui_skills` | 包含 `impeccable/.omp/skills/impeccable` 的 UI 技能根目录 | `D:/skills/ui` |
| `features.suite.mcp.codebase_memory_mcp` | 包含 `codebase-memory-mcp.exe` 的目录 | `D:/tools/codebase-memory-mcp` |
| `features.suite.lsp.jdtls` | Java 语言服务器的启动文件 | `D:/tools/jdtls/bin/jdtls.bat` |
| `features.suite.lsp.pyright` | Pyright 语言服务器的启动文件，不是 `pyright` 检查命令 | `D:/tools/lsp/node_modules/.bin/pyright-langserver.cmd` |
| `features.suite.lsp.typescript_language_server` | TypeScript 语言服务器的启动文件 | `D:/tools/lsp/node_modules/.bin/typescript-language-server.cmd` |
