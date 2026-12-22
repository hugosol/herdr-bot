# 配置 pstack（OMP）

启动 Pi-Argonauts 后，在本机配置文件中替换下列键的 `/*unset*/`，然后重启服务。其他 Suite 已填的共享键无需再填。

| 配置键 | 填写目标 | 示例 |
| --- | --- | --- |
| `features.suite.skills.matt_pocock` | [mattpocock/skills](https://github.com/mattpocock/skills) 仓库根目录，包含 `skills/engineering` 和 `skills/productivity` | `D:/skills/matt-pocock` |
| `features.suite.skills.wayfinder` | [hugosol/oh-my-wayfinder](https://github.com/hugosol/oh-my-wayfinder) 仓库根目录，包含 `skills/to-spec` 和 `skills/to-contract` | `D:/skills/oh-my-wayfinder` |
| `features.suite.mcp.codebase_memory_mcp` | [codebase-memory-mcp 发布包](https://github.com/DeusData/codebase-memory-mcp/releases) 中包含 `codebase-memory-mcp.exe` 的目录 | `D:/tools/codebase-memory-mcp` |
| `features.suite.lsp.jdtls` | Java 启动文件。官方入口与自建并行入口见下文 | `D:/tools/lsp/jdtls.cmd` |
| `features.suite.lsp.pyright` | [Pyright](https://github.com/microsoft/pyright) 的语言服务器启动文件，不是 `pyright.cmd` | `D:/tools/lsp/node_modules/.bin/pyright-langserver.cmd` |
| `features.suite.lsp.typescript_language_server` | [TypeScript Language Server](https://github.com/typescript-language-server/typescript-language-server) 的启动文件 | `D:/tools/lsp/node_modules/.bin/typescript-language-server.cmd` |
| `features.suite.dap.codelldb` | [CodeLLDB 发布包](https://github.com/vadimcn/codelldb/releases) 的解压根目录，不是 `extension` 子目录 | `D:/tools/codelldb` |

保留 `features.suite.skills.matt_pocock_skills` 的引用。它会在 `matt_pocock` 后追加 `/skills`。

## 准备 pstack 生成文件

`core.chat.toolkit` 指向 [hugosol/pi-pidgin](https://github.com/hugosol/pi-pidgin)，不是 [cursor/plugins](https://github.com/cursor/plugins) 的上游源码目录。在 toolkit 根目录执行 `bun install --frozen-lockfile`。

仓库已提交 `pstack-suite/generated/skills`。运行 `bun run pstack:check` 校验生成文件。需要重新生成时，先退出使用同一份 pstack 的会话，再运行 `bun run pstack:build` 和 `bun run pstack:check`。

本机模型绑定不随仓库分发。需要指定子代理模型时，在 OMP 中运行 `/skill:setup-pstack`，按 [pstack 配置说明](https://github.com/hugosol/pi-pidgin/tree/master/pstack-suite) 确认方案。单独执行构建不会替你选择模型。

## 准备依赖

- Suite 直接加载 `entrypoints/omp-auto/codebase-tools.ts`，无需单独编译。
- 下载 Windows x64 的 `codebase-memory-mcp-ui-windows-amd64.zip` 并解压。`mcp.json` 传入 `--ui=true --port=9749`，选带 UI 的版本。
- 在示例目录 `D:/tools/lsp` 中安装语言服务器和 [TypeScript](https://github.com/microsoft/TypeScript)。执行 `npm install pyright typescript-language-server typescript@6`。npm 会在 `node_modules/.bin` 下生成对应的 `.cmd` 文件。`lsp.json` 已传入 `--stdio`。
- 用 `rustup component add rust-analyzer` 安装 [rust-analyzer](https://github.com/rust-lang/rust-analyzer)。默认从 `PATH` 查找它。
- 把 `codelldb-win32-x64.vsix` 当作 ZIP 完整解压。确认 `extension/adapter/codelldb.exe` 存在。不要选 `codelldb-bootstrap.vsix`，也不要只复制 EXE。

## 准备 Java 启动器

将 [Eclipse JDT LS](https://github.com/eclipse-jdtls/eclipse.jdt.ls) 的[官方发行包](https://download.eclipse.org/jdtls/milestones/)解压到 `D:/tools/jdtls`。准备 JDK 21 或更高版本和 Python 3。一次只启动一个实例时，可以直接填 `D:/tools/jdtls/bin/jdtls.bat`。

并行打开同名项目时，默认启动器可能争用同一工作区锁。表中的 `jdtls.cmd` 是自建入口，不在发行包里。要为每个进程分配独立的临时工作区，在 `D:/tools/lsp` 下保存以下两个文件。确认存在  `D:/tools/jdtls/bin/jdtls.py`。

`jdtls.cmd`

```bat
@echo off
python -B "%~dp0launch-jdtls.py" %*
```

`launch-jdtls.py`

```python
from pathlib import Path
import sys
from tempfile import TemporaryDirectory

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'jdtls' / 'bin'))
import jdtls

with TemporaryDirectory(prefix='jdtls-') as root:
    jdtls.main(['-data', str(Path(root) / 'workspace'),
                '-configuration', str(Path(root) / 'config'), *sys.argv[1:]])
```

## 检查依赖

确认后，环境检测执行 `rust-analyzer --version` 和 `typescript-language-server --version`。其余工具只检查入口，不启动服务。

如需覆盖 Pyright 入口，在 `config.toml` 的 `[environment.features.pyright-langserver.executable]` 下分两行填写 `type = "file"` 和 `entry = "D:/tools/lsp/node_modules/.bin/pyright-langserver.cmd"`。换成本机实际路径，保存后重启。
