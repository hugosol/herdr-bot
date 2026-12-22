# 配置 Windows 桌面自动化（OMP）

启动 Pi-Argonauts 后，在本机配置文件中替换下列键的 `/*unset*/`，然后重启服务。其他 Suite 已填的共享键无需再填。

| 配置键 | 填写目标 | 示例 |
| --- | --- | --- |
| `features.suite.repositories.ok_use` | 包含 `.build/skills/ok-use` 和 `.venv/Scripts/python.exe` 的仓库根目录 | `D:/projects/ok-use` |

## 生成本机技能和 Python 环境

下载 [ok-oldking/ok-use](https://github.com/ok-oldking/ok-use) 源码。单独执行 `uv tool install ok-use` 不会生成本包要读的两个路径。不要用 `ok-use setup` 代替下面的步骤，它会更改其他客户端的配置。

准备 Python 3.11 或更高版本和 [uv](https://github.com/astral-sh/uv)。在仓库根目录打开 PowerShell。以下示例使用 ok-use 1.3.0 的 `skill.render` 接口。下面的命令会重写 `.build/skills/ok-use/SKILL.md`，先保存对该文件的手工修改。

```powershell
uv sync
@'
from pathlib import Path
import sys
from ok_use import skill
from ok_use.updates import current_version

out = Path('.build/skills/ok-use/SKILL.md')
out.parent.mkdir(parents=True, exist_ok=True)
out.write_text(skill.render(sys.executable, current_version()), encoding='utf-8')
'@ | .\.venv\Scripts\python.exe -
```

`mcp.json` 默认用 `.venv/Scripts/python.exe -m ok_use` 启动服务。`suite.json` 加载刚生成的技能。技能里写有解释器绝对路径和版本，移动仓库或升级后要重新生成。Pi 和 OMP 可以共用同一份目录。

## 检查依赖

确认后，环境检测对 `features.ok-use.python` 指向的解释器执行 `--version`，不加载 `ok_use`。Pi 和 OMP 包都用 `${environment.features.ok-use.python}`。要换解释器，在 `config.toml` 的 `[environment.features.ok-use.python.executable]` 下分两行填写 `type = 'file'` 和 `entry = 'D:/projects/ok-use/.venv/Scripts/python.exe'`。换成实际路径，用同一个解释器重新生成技能并重启服务。
