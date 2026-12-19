# 配置 Rust-skill（OMP）

启动 herdr-bot 后，在本机配置文件中替换下列键的 `/*unset*/`，然后重启服务。其他 Suite 已填的共享键无需再填。

| 配置键 | 填写目标 | 示例 |
| --- | --- | --- |
| `features.suite.skills.matt_pocock` | 包含 `skills/engineering` 和 `skills/productivity` 的目录 | `D:/skills/matt-pocock` |
| `features.suite.mcp.codebase_memory_mcp` | 包含 `codebase-memory-mcp.exe` 的目录 | `D:/tools/codebase-memory-mcp` |
| `features.suite.dap.codelldb` | CodeLLDB 的 Windows x64 VSIX 解压根目录，包含 `extension/adapter/codelldb.exe` | `D:/tools/codelldb` |

保留 `features.suite.skills.matt_pocock_skills` 的引用。它会在 `matt_pocock` 后追加 `/skills`。

`${cwd}/.omp/rust-skills` 相对本次 Chat 的工作目录，缺少时跳过。`rust-analyzer` 和 `actionbook-mcp` 从 PATH 查找。
