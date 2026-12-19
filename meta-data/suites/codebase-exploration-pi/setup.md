# 配置 代码库探索（Pi）

启动 herdr-bot 后，在本机配置文件中替换下列键的 `/*unset*/`，然后重启服务。其他 Suite 已填的共享键无需再填。

| 配置键 | 填写目标 | 示例 |
| --- | --- | --- |
| `features.suite.skills.wayfinder` | Wayfinder 仓库根目录，包含 `skills` 和 `dependent-skills` | `D:/skills/oh-my-wayfinder` |
| `features.suite.skills.expert_translate` | Expert Translate 的技能目录 | `D:/skills/expert-translate` |
| `features.suite.skills.pdf_book_translate` | PDF Book Translate 的技能目录 | `D:/skills/pdf-book-translate` |
| `features.suite.mcp.codebase_memory_mcp` | 包含 `codebase-memory-mcp.exe` 的目录 | `D:/tools/codebase-memory-mcp` |
| `features.suite.extensions.pi_extensions` | 包含 `pi-web-access/index.ts` 的扩展根目录 | `D:/tools/pi-extensions` |

保留 `features.suite.skills.wayfinder_skills` 的引用。它会在 `wayfinder` 后追加 `/skills`。
