# 配置 Modern Web Guidance（OMP）

启动 herdr-bot 后，在本机配置文件中替换下列键的 `/*unset*/`，然后重启服务。其他 Suite 已填的共享键无需再填。

| 配置键 | 填写目标 | 示例 |
| --- | --- | --- |
| `features.suite.mcp.codebase_memory_mcp` | 包含 `codebase-memory-mcp.exe` 的目录 | `D:/tools/codebase-memory-mcp` |
| `features.suite.lsp.typescript_language_server` | TypeScript 语言服务器的启动文件 | `D:/tools/lsp/node_modules/.bin/typescript-language-server.cmd` |
| `features.suite.repositories.modern_web_guidance` | 包含 `dist/skills-cli/skills/modern-web-guidance` 的仓库根目录 | `D:/projects/modern-web-guidance` |
