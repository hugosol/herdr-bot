# 前端四类视图改造与收尾清单

2026-12-14 审查基线：相对 `9f9f4c0` 的前端工作区改动，含 36 个已跟踪文件和 7 个新增文件。四类视图已完成第一轮统一。以下按编号记录原始问题和已验证的改动，当前状态以复选框为准。

每次可按一个 `UI-xx` 编号独立处理。复现后再修改，验收通过后勾选对应项。P1 为时限内可能无法完成的操作，P2 为交互问题，P3 为一致性和维护建议。建议不等于已批准的业务变更。下文源码路径相对 `frontend/src/`，测试路径相对 `frontend/`。

## 已确认的设计与交互约定

- 沿用 React、TypeScript、Vite 和现有 CSS，保留 NieR 米色底、深灰棕主色、网格纹理、标题投影与逐字动画。系统要求减少动态效果时关闭非必要动画。
- **按视图而非导航入口分类**。例如 Zone 列表属于运行时，文件浏览属于静态展示；Orchestrate 的对话和历史采用两种布局。共用基础控件，不强求所有页面使用同一种容器。
- **Orchestrate 是首个标签，也是首次打开和普通刷新后的默认页；Chat 为第二个标签。** 保留历史深链、HTML 阅读恢复、导航分组滑动、键盘切换和离开未保存草稿时的确认。展开导航时按 Home 应选中 Orchestrate；紧凑模式按当前可见分组导航。
- 常规一级标题桌面 32px、手机 24px；Orchestrate 对话页窄屏标题可缩小，给返回、切换和发起操作留空间。常规正文 14px，辅助信息约 13px。页面边距通常为桌面 24px、手机 16px；手机操作目标至少 44px 高。桌面树状视图允许更密集的行距。

## 已完成的改造

| 视图 | 当前表现与需保留的能力 | 主要维护入口 |
| --- | --- | --- |
| 运行时 | Orchestrate 对话、Chat 当前会话、Zone 列表、Trigger 和发起 Chat 共用圆角面板、表单和主次按钮。面板、内层信息区、控件圆角分别为 16、10、8px。区分等待输入、工作中、离线与最后上报；保留 Zone 路径、ID、Git 状态。发起弹窗的字段区独立滚动。修复空规则列表新增首条 Trigger 时未加载 Bot 目录的问题。 | `app/nier.css`、`chats/ChatCreationDialog.tsx`、`sessions/SessionsPanel.tsx`、`zones/ZonesPanel.tsx`、`triggers/TriggerPanel.tsx` |
| 历史记录 | 桌面表格按字段对齐，窄屏转为带字段名的纵向记录。Chat 跨页搜索，翻页保留搜索条件，切换结果集不保留未保存备忘；保留 Rerun、Resume、Retro。Orchestrate 搜索完整目录，再按 50 条分页，可展开只读正文或 Resume。多页列表首尾均可翻页。 | `chats/HistoryToolbar.tsx`、`chats/history.css`、`chats/ChatPanel.tsx`、`chats/OrchestrateChatHistory.tsx` |
| 任务 | Task、Suite、Bot、Scheduler 采用直角面板、目录选项横向扫入、上下双线和选中反色。保留 Task 三步编辑；其余页面保留原有目录、预览和编辑流程，不强加向导。Bot 和节点编辑时，键盘焦点滚入可见区域。 | `app/Workbench.tsx`、`app/workbench.css`、`tasks/`、`suites/`、`scheduler/` |
| 静态展示 | Config 保留只读配置树，支持文件定位、键值对齐和长路径换行。Zone 文件树、文件预览和 Git 差异共用分栏与选中样式；手机逐层进入并恢复列表位置，差异置于提交表单之前。保留 HTML 阅读、刷新恢复和退出时的其他 URL 参数。 | `app/InspectorHeading.tsx`、`app/inspector.css`、`config/`、`zones/browser/`、`zones/reader/` |

基础样式变量在 `app/styles.css`。`app/NierTitleText.tsx` 已用于 Orchestrate、Trigger、Suite 等标题；`app/NierButton.tsx` 现有 `primary`、`secondary`、`quiet`、`danger`、`danger-confirm` 五种变体。`WorkbenchHeading`、`VisibilityFilter`、`HistoryToolbar` 和 `InspectorHeading` 分别负责各类视图的共同结构。

## 交互问题处理结果

### UI-01 · P1 · 导航抽屉与全局关机接管冲突

- [x] 倒计时自动收起抽屉，聚焦“取消关机”。390px 安全关机壳下已验证触控、键盘、真实取消请求、未确认警告与重试、返回后的焦点与导航。
- **原问题（已复现）**：手机展开导航后，观察流推送关机倒计时。按钮可见，但点击命中导航遮罩，没有发出取消请求。`app/App.tsx` 的 `<main inert={drawerOpen}>` 包含 `server/shutdown/ShutdownControl.tsx`。接管层是普通 `div`，即使视觉上盖住抽屉，也会继承 `inert`。
- **处理**：原生模态接管不受背景禁用状态影响；Esc 不撤销关机，也不关闭提醒。保持 [ADR 0005](adr/0005-backend-authoritative-shutdown-countdown.md) 的后端裁定语义。
- **验收**：在隔离环境使用安全关机壳，禁止真实关机。390px 下先展开导航，再收到倒计时；分别验证触控和键盘可取消、取消请求确实发出、后端确认前不宣称成功。覆盖取消未确认、接管结束后的焦点和导航恢复。参考 `tests/app/serverControlsAcrossTabs.test.tsx`、`tests/server/shutdown.test.tsx`、`browser-tests/app/navigation.spec.ts`；仅断言可见不足以证明可操作。

### UI-02 · P2 · 手机展开导航存在两种布局

- [x] 手机统一使用紧凑导航和覆盖式抽屉，独立保留桌面布局偏好。已验证直达、刷新、700/701px 双向切换、横竖屏、关闭路径、草稿保护和 HTML 阅读恢复。
- **原问题**：手动展开是抽屉；直接访问 `?layout=expanded` 或从桌面展开侧栏缩至 700px 及以下，仍会显示占用正文高度的双行导航。入口：`app/App.tsx`、`app/navigation.css`。
- **验收**：检查直达链接、刷新、701px 与 700px 双向切换、手机横竖屏切换。保留桌面布局偏好；抽屉不挤压正文，Esc、遮罩和选中项可以关闭。取消离开草稿时不切页、不丢输入。参考 `browser-tests/app/navigation.spec.ts`、`browser-tests/app/config.spec.ts` 及 Bot、节点编辑的导航用例。

### UI-03 · P2 · 长历史列表读到底后不便翻页

- [x] 两种历史的多页列表均可从顶部、末尾翻页，翻页后焦点回到列表开头。已验证 0、1、50、51 条和多页、无匹配、末页搜索及清空、备忘、深链、正文和 Resume 目标。
- **原问题**：Chat 原本在表格下方的分页移至顶部；Orchestrate 原本连续展示全部匹配项，现在第 51 条起需翻页。手机读完长列表必须回到顶部。入口：`chats/HistoryToolbar.tsx`、`chats/ChatPanel.tsx`、`chats/OrchestrateChatHistory.tsx`。
- **决定**：Chat 由服务端先搜索再分页；Orchestrate 搜索完整目录，再按每页 50 条展示。
- **验收**：覆盖 0、1、50、51 条及多页、无匹配、末页搜索和清空搜索。核对页码、焦点、备忘草稿、历史深链、展开正文与 Resume 目标。参考 `tests/chats/historyRecords.test.tsx`、`tests/chats/orchestrateInteraction.test.tsx`、`browser-tests/chats/history/historyPagination.spec.ts`。

### UI-04 · P2 · 发起 Chat 弹窗的键盘行为不统一

- [x] 发起 Chat 使用原生模态框。桌面和移动端已验证五个入口的初始焦点、Tab / Shift+Tab、背景隔离、Esc 和焦点恢复；已受理的创建在关闭后继续执行且不重复投递。
- **原问题**：遮罩和 ARIA 声明未隔离背景。现保留标题、独立滚动区和底部操作栏，缩小可用高度时仍可读取长错误并关闭。
- **验收**：从 Orchestrate、Zone、Task、历史记录及 chief bot 进入，检查 Tab/Shift+Tab、关闭后焦点、软键盘和长错误提示。连续按两次 Esc 应保留弹窗和输入。点击关闭后，应能从同一入口重新打开。关闭界面不得重复发起或误取消已受理的创建。参考 `tests/chats/chatCreation.test.tsx`、`browser-tests/app/mobileWorkflow.spec.ts`。

## 一致性与维护建议

- [x] **UI-05 · P3 · 按钮层级与危险操作**。Task、Zone 行内“发起 Chat”降为次操作；删除、取消登记与最终确认分级，保存新组名使用共用按钮。已检查普通、悬停、键盘焦点、禁用及强制颜色状态，保留原确认顺序和提交语义。
- [x] **UI-06 · P3 · 表单与筛选复用**。Trigger 使用共用表单样式，Task 和 Bot 共用可见性、计数及清除筛选控件，分别保留 Agent 和分组筛选。已验证空结果、组合筛选、清除与首条 Trigger 的 Bot 选择。
- [x] **UI-07 · P3 · 清理全局样式**。移除废弃的 `.zone-register` 和 `.zone-form__row` 规则，专属样式归入 `chats/chat-creation.css` 和 `sessions/sessions.css`。已验证不同入口的弹窗尺寸、边框、按钮一致，并回归会话卡片。
- [x] **UI-08 · P3 · 字号、间距与触控区域**。Config 与 Zone 树行保留桌面紧凑密度，窄屏和粗指针的触控目标至少 44px。已验证 320px 手机、768px 触屏平板的长路径、换行、工具栏、键盘焦点及减少动态效果。
- [x] **UI-09 · P3 · 操作文案**。Bot 的新增、刷新、编辑、保存、取消等动作与无障碍名称已统一为中文，保留 Task、Bot、Suite、Map、JSON 字段和协议值。已验证目录、编辑、删除、草稿确认和跨入口操作，以及创建 Bot V2 的预览与编辑入口。

## 验证范围与边界

- 改造阶段已进行 TypeScript/Vite 构建、分阶段 Vitest 和 Playwright 定向回归。最后一轮静态展示与导航检查为 99 个组件测试、10 个浏览器测试通过，**不代表全量前端回归或上述问题已经通过验收**。
- 已对照桌面、平板、手机实图。静态展示检查覆盖 320、390、720、721、768、1024、1440px；其他页面按各自断点检查。手机为浏览器视口模拟，不等同于真机验收。品牌米色、标题投影和树状分隔线属于保留项，不因设计工具告警直接替换。
- 已修正 `browser-tests/scheduler/bots/schedulerBotEditing.spec.ts` 和 `browser-tests/scheduler/maps/schedulerNodeEditing.spec.ts` 的 Home 目标。Bot 草稿导航改用现有 `#chat/history/<编码后的 Chat ID>`，不再指向退役的 workflow 链接。
- 本轮按[测试指引](agents/testing.md)使用打包页面、隔离后端及记录型安全关机壳，未操作真实用户会话、生产数据或真实关机能力。已在 390、768、1440px 验证“取消关机”的焦点和实际点击命中，包括导航抽屉和发起 Chat 弹窗被打断后的恢复。
- [P23 浏览器验收](../frontend/browser-tests/scheduler/scriptMigrationAcceptance.spec.ts)已改用独立的 `create-bot-v2.json` 并通过。已核对两个节点共用 `request`、`bot_requirements` 交接、`created_bot` 输出声明、两个 Bot 的 Task 绑定及页面与接口读回。仅检查定义和发起表单，不执行 Run 或实际创建 Bot。以上为定向回归，不代表全量通过。
