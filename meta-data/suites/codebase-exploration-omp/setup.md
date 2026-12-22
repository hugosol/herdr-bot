# 配置 代码库探索（OMP）

启动 Pi-Argonauts 后，在本机配置文件中替换下列键的 `/*unset*/`，然后重启服务。其他 Suite 已填的共享键无需再填。

| 配置键 | 填写目标 | 示例 |
| --- | --- | --- |
| `features.suite.skills.wayfinder` | [hugosol/oh-my-wayfinder](https://github.com/hugosol/oh-my-wayfinder) 仓库根目录，保留 `skills` 和 `dependent-skills` | `D:/skills/oh-my-wayfinder` |
| `features.suite.skills.expert_translate` | [hugosol/expert-translate](https://github.com/hugosol/expert-translate) 根目录，直接包含 `SKILL.md` | `D:/skills/expert-translate` |
| `features.suite.skills.pdf_book_translate` | [hugosol/pdf-book-translate](https://github.com/hugosol/pdf-book-translate) 根目录，保留 `SKILL.md` 和配套文件 | `D:/skills/pdf-book-translate` |
| `features.suite.skills.zephinel` | [Zephinel/skills](https://github.com/Zephinel/skills) 仓库内的 `skills` 子目录，不是仓库根目录 | `D:/skills/Zephinel/skills/skills` |
| `features.suite.mcp.codebase_memory_mcp` | [codebase-memory-mcp 发布包](https://github.com/DeusData/codebase-memory-mcp/releases) 中包含 `codebase-memory-mcp.exe` 的目录 | `D:/tools/codebase-memory-mcp` |
| `features.suite.lsp.jdtls` | Java 启动文件。官方入口与自建并行入口见下文 | `D:/tools/lsp/jdtls.cmd` |
| `features.suite.lsp.pyright` | [Pyright](https://github.com/microsoft/pyright) 的语言服务器启动文件，不是 `pyright.cmd` | `D:/tools/lsp/node_modules/.bin/pyright-langserver.cmd` |
| `features.suite.lsp.typescript_language_server` | [TypeScript Language Server](https://github.com/typescript-language-server/typescript-language-server) 的启动文件 | `D:/tools/lsp/node_modules/.bin/typescript-language-server.cmd` |

保留 `features.suite.skills.wayfinder_skills` 的引用。它会在 `wayfinder` 后追加 `/skills`。

两个翻译技能的链接取自各自仓库的 Git 远端。若 GitHub 返回 404，请向维护者确认地址和访问权限，或使用已有的完整副本。不要只复制 `SKILL.md`。

## 准备依赖

- `core.chat.toolkit` 指向 [hugosol/pi-pidgin](https://github.com/hugosol/pi-pidgin) 根目录。在该目录执行 `bun install --frozen-lockfile`。Suite 直接加载 `entrypoints/omp-auto/codebase-tools.ts`，无需单独编译。
- 下载 Windows x64 的 `codebase-memory-mcp-ui-windows-amd64.zip` 并解压。`mcp.json` 传入 `--ui=true --port=9749`，选带 UI 的版本。
- 在示例目录 `D:/tools/lsp` 中安装语言服务器和 [TypeScript](https://github.com/microsoft/TypeScript)。执行 `npm install pyright typescript-language-server typescript@6`。npm 会在 `node_modules/.bin` 下生成对应的 `.cmd` 文件。`lsp.json` 已传入 `--stdio`。
- 用 `rustup component add rust-analyzer` 安装 [rust-analyzer](https://github.com/rust-lang/rust-analyzer)。默认从 `PATH` 查找它。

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
