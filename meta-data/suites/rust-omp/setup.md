# 配置 Rust-skill（OMP）

启动 Pi-Argonauts 后，在本机配置文件中替换下列键的 `/*unset*/`，然后重启服务。其他 Suite 已填的共享键无需再填。

| 配置键 | 填写目标 | 示例 |
| --- | --- | --- |
| `features.suite.skills.matt_pocock` | [mattpocock/skills](https://github.com/mattpocock/skills) 仓库根目录，包含 `skills/engineering` 和 `skills/productivity` | `D:/skills/matt-pocock` |
| `features.suite.mcp.codebase_memory_mcp` | [codebase-memory-mcp 发布包](https://github.com/DeusData/codebase-memory-mcp/releases) 中包含 `codebase-memory-mcp.exe` 的目录 | `D:/tools/codebase-memory-mcp` |
| `features.suite.dap.codelldb` | [CodeLLDB 发布包](https://github.com/vadimcn/codelldb/releases) 的解压根目录，不是 `extension` 子目录 | `D:/tools/codelldb` |

保留 `features.suite.skills.matt_pocock_skills` 的引用。它会在 `matt_pocock` 后追加 `/skills`。

## 准备 Rust 技能

`core.chat.toolkit` 指向 [hugosol/pi-pidgin](https://github.com/hugosol/pi-pidgin)，不要直接填上游 [actionbook/rust-skills](https://github.com/actionbook/rust-skills)。在 toolkit 根目录执行 `bun install --frozen-lockfile`。

仓库已提交 `rust-suite/generated/skills`。运行 `bun run rust:check` 校验生成文件。需要重新生成时，在 toolkit 根目录执行 `bun run rust:build`，再运行 `bun run rust:check`。

项目专属技能另行生成。在 Cargo 项目或 workspace 根目录发起 Chat，执行 `/sync-crate-skills`。下次从这个目录启动时，OMP 会加载 `${cwd}/.omp/rust-skills`。不需要项目技能时可以跳过。

## 准备依赖

- Suite 直接加载 `entrypoints/omp-auto/codebase-tools.ts`，无需单独编译。
- 下载 Windows x64 的 `codebase-memory-mcp-ui-windows-amd64.zip` 并解压。`mcp.json` 传入 `--ui=true --port=9749`，选带 UI 的版本。
- 用 `rustup component add rust-analyzer` 安装 [rust-analyzer](https://github.com/rust-lang/rust-analyzer)。默认从 `PATH` 查找它。
- 把 `codelldb-win32-x64.vsix` 当作 ZIP 完整解压。确认 `extension/adapter/codelldb.exe` 存在。不要选 `codelldb-bootstrap.vsix`，也不要只复制 EXE。
- 用 `npm install -g @actionbookdev/mcp` 安装 [Actionbook](https://github.com/actionbook/actionbook)，默认从服务进程的 `PATH` 查找 `actionbook-mcp`。查询文档还需 [agent-browser](https://github.com/vercel-labs/agent-browser) 和浏览器。

## 检查依赖

确认后，环境检测执行 `rust-analyzer --version`。其余工具只检查入口，不启动服务。
