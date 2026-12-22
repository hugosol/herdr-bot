# scheduler 页面与开发参考

定义、保存与公开接口的权威契约见 [scheduler 运行参考](../meta-data/docs/scheduler.md)。

scheduler 管理服务级 Map、node 与共享 Bot 的静态定义；定义保存和浏览不发起 Agent、不调度工作。安装见 [README](../README.cn.md#构建与运行)，可复制样例与隔离操作见 [体验指引](example/README.md)。本页说明定义读写，不把尚未绑定的定义当成可以启动的 Run。

在第一组选 **scheduler** 管理 Map，在第二组选 **bot** 管理共享 Bot。Bot 页 **refresh** 重新读取 Bot；Map 页 **刷新全部** 重新读取目录、当前 Map 及 Bot。查看、筛选和刷新都不会执行工作。

Map 目录可按名称、文件名或组名搜索，并与分组筛选组合使用。筛选不改变当前选择或定义；修改分组见[定义分组](../meta-data/docs/usage.md#taskbot-与-map-分组)。无定义、无匹配和读取失败是不同结果。

## 定义职责与唯一格式

只接受这一种命名字段格式，没有 `schema_version` 或运行时旧格式兼容。旧 Map 的 `input_requirements`／`input_files`、旧 node 的 `parameters`、旧 Bot 的 `use_when`、`plan_guide`、`node_guide`、`inputs`、`outputs`、`implementation` 都是未知字段，连同版本 1 也明确拒绝。上线前停止服务、备份旧文件，再由规划者改写为新格式：把业务参数整理成 `input` 原文，明确选择 `dock` ID。不能从旧业务参数猜测 Task／Dock 绑定。未转换的旧 Map／Bot 保留在配置定义目录之外；新版不会以旧字段或离线副本作为读取回退。不改写旧 Run 或 Agent 记录。

### 输入来源字段切换

本次切换不迁移旧 Run 的冻结 Map 或执行记录。升级前停止旧 Run 的管理和执行活动，并停止后端，将旧 Run 目录整体移到配置的 Run 根目录之外离线保留；不要删除业务产物、Agent 历史或只改冻结 Map 的部分字段。所有旧 Run，包括未结束的 Run，均退出在线使用，需要继续的工作从新版 Map 重新发起。归档不代表旧工作已经完成，也不会自动关闭已有 Agent。

### node 策略编辑

节点详情与编辑共用对应布局：桌面左侧为前置依赖及其下方的 `input_rule`，右侧为后继节点及其下方的 `output_rule`，规则标题对齐；手机按前置／输入、后继／输出两组依次排列。规则仍通过 JSON 编辑，不改变依赖或材料引用的含义。

在 scheduler 选中节点后点“修改 node”，或从“新增 node”开始：

`node_id` 是独立身份输入，编辑已有节点时只读。用独立控件设置 `dock`、`auto_approved`、`auto_close` 和 `end_node`。关闭 Tab 会终止 Tab 内终端及相关进程。结束节点不使用批准或自动关闭设置；取消结束节点后可继续编辑原值。脚本策略冲突会保留并显示原值，显式修正后再保存。

常用表单编辑标题、Bot ID、输入和前置依赖；后继依赖与关联的 Task.prompt 只读。用 **JSON 编辑** 编辑 `input_rule`、`output_rule` 等内容字段。内容 JSON 不得包含 `node_id`、`dock`、`auto_approved`、`auto_close` 或 `end_node`，避免与独立控件形成双重来源。保存合并内容对象和独立设置，不丢其他字段。无效 JSON 或非对象保留原文，不写文件；在草稿中切换模式不会静默覆盖内容。内容和独立设置均受离开确认保护，放弃不写定义。

## 从选中 Map 校验启动配置

Map 上方的 **开始** 单独一行，与新增 node、分组、公开规则编辑和删除操作分开；点击只展开发起表单，不创建 Run。表单中的 **▶ 发起流程** 单独一行，执行原有再次预检与启动；校验、刷新选项和返回 Map 另行排列。两处执行按钮在手机上占满可用宽度。

拒绝保留发起页并逐项指出错误及来源 node／Bot／Task。用“修正 node”回到原 node 编辑器，用“修正 Bot”回到共享 Bot 配置，用“修正 Task”直接打开原 Task 编辑器；Task 已删除时明确显示不存在，不转成新增或默认 Task。Dock 错误可回到 Dock 登记入口，或回到原 node 修改 Dock ID。原 Map 文件损坏时按错误修复配置目录中的文件。修正后返回 scheduler，显式重新校验；刷新启动选项可重读 Task 和 Dock，不自动重试启动。

## 目录与定义管理

从外侧 **bot** 选择共享定义，不从 node 明细打开第二份编辑器。可按名称或 ID 筛选。切换 `when`、`description`、`input_rule`、`output_rule` 阅读能力摘要，`json` 为只读原始定义。Task 栏读取当前名称，未绑定、引用不存在或读取失败时给出相应提示。回到 **scheduler** 时重新读取来源，保留仍存在的 node 选择。窄屏可用 **返回 Map** 回到节点清单，未保存修改仍须确认。

## HTTP interface 与路径边界

复验入口与安全边界见[测试指引](agents/testing.md)。用 `cargo test --manifest-path backend/Cargo.toml --test workflow_dispatch map_rules::` 检查真实 HTTP 保存、公开 ID 与独立文件读回；用 `npm --prefix frontend run test:browser:build -- schedulerNodeEditing.spec.ts --workers=1` 检查页面编辑和重载。定义检查须区分成功保存的读回与失败或取消后原始字节不变。定义、页面及预检证据不证明真实 Agent 已启动或消费材料，也不证明业务脚本执行成功。
