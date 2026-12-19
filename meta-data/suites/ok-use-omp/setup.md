# 配置 Windows 桌面自动化（OMP）

启动 herdr-bot 后，在本机配置文件中替换下列键的 `/*unset*/`，然后重启服务。其他 Suite 已填的共享键无需再填。

| 配置键 | 填写目标 | 示例 |
| --- | --- | --- |
| `features.suite.repositories.ok_use` | 包含 `.build/skills/ok-use` 和 `.venv/Scripts/python.exe` 的仓库根目录 | `D:/projects/ok-use` |
