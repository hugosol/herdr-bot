# 配置 网页访问（Pi）

启动 Pi-Argonauts 后，在本机配置文件中替换下列键的 `/*unset*/`，然后重启服务。其他 Suite 已填的共享键无需再填。

| 配置键 | 填写目标 | 示例 |
| --- | --- | --- |
| `features.suite.extensions.pi_extensions` | [pi-web-access](https://github.com/nicobailon/pi-web-access) 的父目录，包含 `pi-web-access/index.ts` | `D:/tools/pi-extensions` |

## 准备依赖

将仓库放到 `features.suite.extensions.pi_extensions` 下，目录名保留为 `pi-web-access`。在 `pi-web-access` 根目录使用 Node.js 22.19 或更高版本执行 `npm ci`。本包直接加载 `index.ts`，无需构建 `dist`。只用 `pi install` 全局安装不会自动填好这个路径。
