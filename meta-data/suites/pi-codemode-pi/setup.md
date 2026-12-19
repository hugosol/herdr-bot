# 配置 codemode（Pi）

启动 herdr-bot 后，在本机配置文件中替换下列键的 `/*unset*/`，然后重启服务。其他 Suite 已填的共享键无需再填。

| 配置键 | 填写目标 | 示例 |
| --- | --- | --- |
| `features.cleanup.temp` | “C盘清理大师”要检查的用户临时目录，不要填整个磁盘 | `C:/Users/your-user/AppData/Local/Temp` |

此项只供清理 Task 定位检查范围。填写目录不会触发清理。
