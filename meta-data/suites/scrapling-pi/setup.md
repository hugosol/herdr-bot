# 配置 Scrapling（Pi）

启动 herdr-bot 后，在本机配置文件中替换下列键的 `/*unset*/`，然后重启服务。其他 Suite 已填的共享键无需再填。

| 配置键 | 填写目标 | 示例 |
| --- | --- | --- |
| `features.suite.extensions.pi_extensions` | 包含 `pi-web-access/index.ts` 的扩展根目录 | `D:/tools/pi-extensions` |
| `features.roots.myhub` | “GitHub Trending 推荐”用来比对已下载项目的本地仓库父目录 | `D:/projects/github` |
| `features.server.proxy` | “GitHub Trending 推荐”使用的代理地址，不含凭据、路径或查询参数 | `http://127.0.0.1:10808` |

`scrapling-mcp` 从 PATH 查找。代理由多个功能共用，启用 pi-durable 时请用 HTTP 代理。
