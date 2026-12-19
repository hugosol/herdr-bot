# 配置 Browse 浏览器自动化（Pi）

启动 herdr-bot 后，在本机配置文件中替换下列键的 `/*unset*/`，然后重启服务。其他 Suite 已填的共享键无需再填。

| 配置键 | 填写目标 | 示例 |
| --- | --- | --- |
| `features.suite.mcp.browse` | `@opencode/browse` 安装目录中直接包含 `browse.exe` 的目录 | `D:/tools/browse-windows-x64/bin` |
