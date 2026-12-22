# 配置 代码库探索（Pi）

启动 Pi-Argonauts 后，在本机配置文件中替换下列键的 `/*unset*/`，然后重启服务。其他 Suite 已填的共享键无需再填。

| 配置键 | 填写目标 | 示例 |
| --- | --- | --- |
| `features.suite.skills.wayfinder` | [hugosol/oh-my-wayfinder](https://github.com/hugosol/oh-my-wayfinder) 仓库根目录，保留 `skills` 和 `dependent-skills` | `D:/skills/oh-my-wayfinder` |
| `features.suite.skills.expert_translate` | [hugosol/expert-translate](https://github.com/hugosol/expert-translate) 根目录，直接包含 `SKILL.md` | `D:/skills/expert-translate` |
| `features.suite.skills.pdf_book_translate` | [hugosol/pdf-book-translate](https://github.com/hugosol/pdf-book-translate) 根目录，保留 `SKILL.md` 和配套文件 | `D:/skills/pdf-book-translate` |
| `features.suite.mcp.codebase_memory_mcp` | [codebase-memory-mcp 发布包](https://github.com/DeusData/codebase-memory-mcp/releases) 中包含 `codebase-memory-mcp.exe` 的目录 | `D:/tools/codebase-memory-mcp` |
| `features.suite.extensions.pi_extensions` | [pi-web-access](https://github.com/nicobailon/pi-web-access) 的父目录，包含 `pi-web-access/index.ts` | `D:/tools/pi-extensions` |

保留 `features.suite.skills.wayfinder_skills` 的引用。它会在 `wayfinder` 后追加 `/skills`。

两个翻译技能的链接取自各自仓库的 Git 远端。若 GitHub 返回 404，请向维护者确认地址和访问权限，或使用已有的完整副本。不要只复制 `SKILL.md`。

## 准备依赖

- `core.chat.toolkit` 指向 [hugosol/pi-pidgin](https://github.com/hugosol/pi-pidgin) 根目录。在该目录执行 `bun install --frozen-lockfile`。Suite 直接加载 `entrypoints/pi-auto/codebase-tools.ts`，无需单独编译。
- 将仓库放到 `features.suite.extensions.pi_extensions` 下，目录名保留为 `pi-web-access`。在 `pi-web-access` 根目录使用 Node.js 22.19 或更高版本执行 `npm ci`。本包直接加载 `index.ts`，无需构建 `dist`。只用 `pi install` 全局安装不会自动填好这个路径。
- 下载 Windows x64 的 `codebase-memory-mcp-ui-windows-amd64.zip` 并解压。`mcp.json` 传入 `--ui=true --port=9749`，选带 UI 的版本。

## 检查依赖

环境检测只检查 `codebase-memory-mcp.exe` 入口，不启动 MCP 服务或检查 UI 端口。
