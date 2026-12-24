# scheduler 页面与开发参考

定义、保存与公开接口的权威契约见 [scheduler 运行参考](../meta-data/docs/scheduler.md)。

scheduler 管理服务级 Map、node 与共享 Bot 的静态定义；定义保存和浏览不发起 Agent、不调度工作。安装见 [README](../README.cn.md#构建与运行)，可复制样例与隔离操作见 [体验指引](example/README.md)。本页说明定义读写，不把尚未绑定的定义当成可以启动的 Run。

在第一组选 **scheduler** 管理 Map，在第二组选 **bot** 管理共享 Bot。Bot 页 **refresh** 重新读取 Bot；Map 页 **刷新全部** 重新读取目录、当前 Map 及 Bot。查看、筛选和刷新都不会执行工作。

Map 目录可按名称、文件名或组名搜索，并与分组筛选组合使用。筛选不改变当前选择或定义；修改分组见[定义分组](../meta-data/docs/usage.md#taskbot-与-map-分组)。无定义、无匹配和读取失败是不同结果。

## 定义职责与唯一格式

Map 和 Bot 只接受[当前定义格式](../meta-data/docs/scheduler.md)，不使用 `schema_version`。节点业务指示写入 `input_message`，工作位置由 `dock` 指定。修改定义不会改写已启动 Run 的冻结 Map、执行记录或 Agent 历史。

### node 策略编辑

节点详情优先显示本次输入和 Task 固定指示。点当前批准方式或关闭策略可切换，**保存** 后生效，**取消** 放弃本次修改。展开 **更多配置** 查看前置和后继；在 **文件流转** 核对文件的来源与使用节点。

需要修改其他字段时，选中节点后点 **编辑**，或从 **新增节点** 开始：

`node_id` 是独立身份输入，编辑已有节点时只读。用独立控件设置 `dock`、`auto_approved`、`auto_close` 和 `end_node`。关闭 Tab 会终止 Tab 内终端及相关进程。结束节点不使用批准或自动关闭设置；取消结束节点后可继续编辑原值。脚本策略冲突会保留并显示原值，显式修正后再保存。

常用表单编辑标题、Bot ID、输入和前置依赖；后继依赖与关联的 Task.prompt 只读。用 **JSON 编辑** 编辑 `inputs`、`outputs` 等内容字段。内容 JSON 不得包含 `node_id`、`dock`、`auto_approved`、`auto_close` 或 `end_node`，避免与独立控件形成双重来源。保存合并内容对象和独立设置，不丢其他字段。无效 JSON 或非对象保留原文，不写文件；在草稿中切换模式不会静默覆盖内容。内容和独立设置均受离开确认保护，放弃不写定义。

## 检查定义

在 Map 中声明每份交接文件的变量。公开输入指定文件或文本，公开输出引用要交付的变量。节点的本地名称分别映射到这些变量。同一文件原地修订只传输入。生产新文件才声明节点输出。见[完整示例](../meta-data/docs/scheduler.md#定义职责与唯一格式)。

保存不会检查依赖和变量来源。即使图中有环或引用暂缺，也可继续编辑。点 **检查** 汇总当前 Map 和子 Map 的问题。按调用链和形参修正错误后重新检查。警告不阻止发起。只读 API 见[保存与校验边界](../meta-data/docs/scheduler.md#保存与校验边界)。

## 从选中 Map 校验启动配置

从节点视图或文件流转视图点 **发起 Map**，在同一窗口核对管理者 Task、Dock、流程参数和本次要求。缺少必需输入时可以先发起，依赖它的节点须等管理者补交后才能派发。点击 **确认发起** 时检查定义和配置。直接发起成功后，Console 打开新管理者对话。详见[发起操作](../meta-data/docs/scheduler.md#从选中-map-校验启动配置)。

拒绝保留发起页并逐项指出错误及来源 node／Bot／Task。用“修正 node”回到原 node 编辑器，用“修正 Bot”回到共享 Bot 配置，用“修正 Task”直接打开原 Task 编辑器；Task 已删除时明确显示不存在，不转成新增或默认 Task。Dock 错误可回到 Dock 登记入口，或回到原 node 修改 Dock ID。原 Map 文件损坏时按错误修复配置目录中的文件。修正后返回 scheduler，重新核对并确认发起；**刷新选项** 可重读 Task 和 Dock，不自动重试启动。

## 目录与定义管理

从外侧 **bot** 选择共享定义，不从 node 明细打开第二份编辑器。可按名称或 ID 筛选。切换 `when`、`description`、`input_rule`、`output_rule` 阅读能力摘要，`json` 为只读原始定义。Task 栏读取当前名称，未绑定、引用不存在或读取失败时给出相应提示。回到 **scheduler** 时重新读取来源，保留仍存在的 node 选择。窄屏可用 **返回 Map** 回到节点清单，未保存修改仍须确认。

## HTTP interface 与路径边界

复验入口与安全边界见[测试指引](agents/testing.md)。用 [HTTP 接口](../meta-data/docs/scheduler.md#http-interface-与路径边界)核对保存、检查和重新读取。定义检查须区分成功保存的读回与失败或取消后原始字节不变。定义、页面及预检证据不证明真实 Agent 已启动或消费材料，也不证明业务脚本执行成功。
