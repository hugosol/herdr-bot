# 创建bot-V2 材料契约

准备或消费材料时读取对应章节。文件位置使用本次命名绑定；需求、约束、已有确认及参考资料路径与用途由本次要求提供。

## target_type 与 target_ref

发起时分别填写两个必填文本参数。节点从同名绑定中读取原文。

| `target_type` | `target_ref` |
| --- | --- |
| `task` | 既有 normal Task 的 ID 或能唯一定位它的名称。 |
| `map` | 既有 Map 的文件名或能唯一定位它的名称。 |
| `script` | 既有 TypeScript 脚本的相对路径，遵循产品仓库 meta-data/docs/scheduler.md「TypeScript 脚本目标的表示契约」。 |

需求对齐者核实实际目标，遇到歧义请用户澄清。将准确身份记入 `bot_requirements`，保留两份原始输入不变。

设计创建者读取同一组输入，结合 `bot_requirements` 中的准确身份读取目标的当前配置或源码。

## bot_requirements

需求对齐者按「Bot 需求对齐者」Task 的“交付需求”要求生成 UTF-8 Markdown 文件。保留已确认结论及必要上下文，不另行生成目标快照。

## created_bot

按交接要求生成 created_bot 身份文件，指向本次实际创建的 Bot。身份文件用于定位，当前配置按该 ID 从服务读取。

## 材料写入授权

调用本流程即允许在本次运行提供的内部材料位置，新建必需交接文件；覆盖已有文件仍须明确授权。
