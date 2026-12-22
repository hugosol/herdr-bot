# 配置 codemode（Pi）

启动 Pi-Argonauts 后，在本机配置文件中替换下列键的 `/*unset*/`，然后重启服务。其他 Suite 已填的共享键无需再填。

| 配置键 | 填写目标 | 示例 |
| --- | --- | --- |
| `features.cleanup.temp` | “C盘清理大师”要检查的用户临时目录，不要填整个磁盘 | `C:/Users/your-user/AppData/Local/Temp` |

此项只供清理 Task 定位检查范围。填写目录不会触发清理。

## codemode 来源

本包通过 [pi-pidgin 的 pi-suite 扩展](https://github.com/hugosol/pi-pidgin/tree/master/extensions/pi-suite) 启用 `codemode: "only"`。`core.chat.toolkit` 指向 pi-pidgin 根目录，在那里执行 `bun install --frozen-lockfile`。无需另行编译 codemode 或手写 `pi-suite.json`。

`features.cleanup.temp` 是本机目录，没有对应的 GitHub 下载项。
