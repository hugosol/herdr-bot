# Pi-Argonauts：用户自定义按钮设计

*设计草案 · 2026 年 12 月 15 日*

## 1. 用户能扩展什么

用户可以把已经配置好的 Task 变成页面上的按钮。比如在历史会话行放「复盘这次对话」，在全局操作区放「Chief」，或在文件行放「用这个文件发起任务」。目标读者是能直接编写配置的开发者：提供文档、校验规则和可复制示例，不做可视化编辑器。

宿主决定「这是哪条记录」，用户决定「这个区域里有哪些按钮、怎么排」。一份配置可以在每条历史记录上复用；点击第 B 行，宿主就用 B 的会话引用。配置不写死具体的 sessionId，也不查询 React 内部状态。

## 2. 对外保留三个扩展点

* 位置（slot）：公开稳定的语义 ID，而不是像素坐标或 CSS 选择器。宿主控制区域边界与视觉样式；用户通过 order 控制区域内顺序。建议按 order 升序，再按按钮 ID 打破并列。第一版不开放分组、任意 DOM 插入或自定义组件。  
* 上下文（context）：每个插槽只公开该位置能可靠提供的属性。历史会话行提供这条原生记录的 {agentId, sessionId, harness}；文件行提供 {dockId, relativePath}；全局操作区不默认有当前文件或 Dock。宿主在点击时从被点击的那一行获取值，不信任清单伪造的记录身份。  
* 预设（taskId）：引用已登记的 Task 稳定 ID，不复制 Task 内容。Task 决定发起时使用的预设；按钮不改 Task，也不把一个普通 Agent 变成 Chief。

动作（action）由宿主解释。它说明如何把上下文和预设交给现有流程，而不是一个可指定任意 URL、命令或 JS 回调的第四个扩展系统。第一版以「打开现有入口」为准，保留原来的选择和确认，不增加点击即提交。

## 3. 配置示例

下面是拟议的版本 1 接口，插槽 ID、动作名与绑定名均为设计示例，当前版本不能直接加载。建议发布 JSON Schema，并在文档中列出每个插槽的上下文、允许动作和所需字段。

### Retro：对应当前历史会话行

```json
{
  "version": 1,
  "id": "retro-button",
  "slot": "history.session.actions",
  "order": 20,
  "label": "复盘这次对话",
  "taskId": "task-retro",
  "action": { "type": "openRetro", "context": "nativeSession" }
}
```

nativeSession 是该插槽公开的整条会话引用。复用现有 Retro 弹窗，预选 task-retro，保留后端对 Agent 归属和原生会话身份的核验，不自动提交，也不猜测最新会话。普通 Agent 工具栏不能凭 Agent ID 复用这个动作；以后若要支持，先明确选哪条原生记录。参见[现有 Retro 契约](https://github.com/hugosol/pi-argonauts/blob/996b446c352a83f460047f3e9d17ef8048237c54/meta-data/docs/usage.md#L664-L674)。

### Chief：复用当前 Chief 入口

```json
{
  "version": 1,
  "id": "chief-button",
  "slot": "global.actions",
  "order": 10,
  "label": "Chief",
  "taskId": "durable-chief-bot",
  "action": { "type": "openOrConfigureChief" }
}
```

已有当前 Chief 就定位；正在发起、结果不明或查询失败就显示状态，不再新建。只有确认没有当前 Chief，才打开现有配置窗口；taskId 只在这时用于预选，且必须是兼容的 Chief Task。仍由服务端处理并发占位，不经普通 Agent 发起入口。参见[现有 Chief 入口](https://github.com/hugosol/pi-argonauts/blob/996b446c352a83f460047f3e9d17ef8048237c54/meta-data/docs/usage.md#L579-L603)。

### 下一条验证：针对当前文件发起 Task

在 dock.file.actions 提供稳定的文件引用 {dockId, relativePath}，通过普通发起弹窗预选 Task。文件如何进入 Task 输入，应复用现有正式材料契约；若普通发起入口还不能接这类引用，先记录缺口，不借按钮配置拼绝对路径或增设绕行入口。

## 4. 已打包应用怎么加载

1. 首次发布时，在 Axum 增加清单读取与校验，在 React 的目标区域放置扩展渲染入口。仓库当前由 Axum 提供磁盘上的前端文件；Vite 构建会清空 backend/static，用户清单必须放在独立配置目录，如 ui-contributions/。参见[前端输出设置](https://github.com/hugosol/pi-argonauts/blob/996b446c352a83f460047f3e9d17ef8048237c54/frontend/vite.config.ts#L1-L10)和 [Axum 静态服务](https://github.com/hugosol/pi-argonauts/blob/996b446c352a83f460047f3e9d17ef8048237c54/backend/src/lib.rs#L348-L361)。  
2. 服务端只把通过校验的清单提供给前端，不公开整个配置目录。React 渲染宿主提供的按钮组件，在点击时解析当下的行上下文，再分派到允许的宿主动作。运行时仍核验 Task、上下文和动作是否适用。  
3. 建议第一版明确采用「改清单 → 重启服务 → 刷新页面」，无需重编译 Rust 或重打包 React。未知版本、重复 ID、未知插槽或不兼容的动作记录诊断，只影响对应按钮；缺必需上下文时不给出可执行的误导入口。暂不承诺热重载。

## 5. 第一版验收

* 同一个二进制和同一份前端产物下，分别新增、改顺序、删除按钮。验证不会影响内置动作或修改 Task 定义；无效清单不会拖垮其他按钮。  
* 同一个 Agent 有两条原生记录，点 B 行，弹窗只引用 B，且不自动发起。缺少有效记录时不换用 A，也不从普通 Agent ID 猜测。  
* 存在当前 Chief 时只定位；两个页面同时尝试配置或发起时，沿用现有并发约束，自定义入口不会另起第二个 Chief；启动结果不明时不自动重试。

发布门槛：扩展作者只看文档与示例，就能用清单把另一个已配置的 Task 放进兼容的插槽；调整宿主页面结构后，只要插槽和上下文语义不变，原清单无需修改。本稿没有修改或部署代码。
