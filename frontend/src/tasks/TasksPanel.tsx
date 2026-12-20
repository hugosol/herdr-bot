import { useEffect, useMemo, useRef, useState, type FormEvent } from 'react'

import { ChatNameRuleEditor } from './ChatNameRuleEditor'
import { TaskCard, TaskCardPreview, cardStyles, defaultCardStyle } from './TaskCard'
import { indexBotsByTask, isTaskVisible } from './taskVisibility'
import { modelCompatibility } from './TaskModelControls'
import { TaskSelectionControls, TaskSuiteControl, skillUnavailable, suiteCompatibility } from './TaskSelectionControls'
import { ChatCreationDialog } from '../chats/ChatCreationDialog'
import type { OrchestrateChat } from '../controllers/chatController'
import { NierButton } from '../app/NierButton'
import { VisibilityFilter, WorkbenchHeading } from '../app/Workbench'
import { EditableTitle } from '../app/EditableTitle'
import {
  createTask,
  deleteTask,
  fetchTasks,
  missingTaskReason,
  updateTask,
  updateTaskGroup,
  type Task,
  type TaskInput,
  type TaskList,
  type TaskOptions,
  type TaskResult,
} from '../controllers/taskController'
import { fetchZones, type ZoneRegistration } from '../controllers/zoneController'
import { listBots, type Bot } from '../controllers/botController'
import { EntityGroups, GroupButton } from '../app/entityGroups'
import { EntityLinkLabel } from '../app/EntityLinkLabel'
import { INITIAL_CHAT_NAME, renderChatNameExample } from './chatNaming'
import { suiteOption } from '../controllers/suiteController'

const cardFaces = [
  { id: 'front', label: '正面' },
  { id: 'back', label: '背面' },
] as const

type Feedback = {
  kind: 'success' | 'error'
  text: string
}

type Dialog = { kind: 'create' } | { kind: 'edit'; id: string }

/** 把一次失败归一化成面向使用者的说明；未得到可用响应时明确说“无法确认”。 */
function describeFailure(result: TaskResult, action: string): string {
  return result.kind === 'rejected'
    ? result.message
    : `无法确认 Task${action}结果：请求没有得到可用响应。`
}

/** Task 的展示值：默认值不显示成具体模型或级别。 */
function modelLabel(task: Pick<Task, 'model'>): string {
  return task.model === 'default' ? '沿用 Agent 默认值' : task.model
}

function thinkingLabel(task: Pick<Task, 'thinking'>): string {
  return task.thinking === 'default' ? '沿用 Agent 默认值' : task.thinking
}

function skillLabel(task: Pick<Task, 'skill'>): string {
  return task.skill === null ? '无' : `/${task.skill}`
}

function suiteLabel(task: Pick<Task, 'suite'>, options: TaskOptions): string {
  if (task.suite == null) return '不选 Suite'
  const suite = options.suites?.find(suite => suite.id === task.suite)
  return suite ? suiteOption(suite) : `${task.suite}（不可用）`
}

/** 新增 Task 的初始表单：agent 必须有固定选择，其余使用默认值。 */
function emptyDraft(): TaskInput {
  return {
    name: '',
    chatName: INITIAL_CHAT_NAME,
    agent: 'omp',
    taskType: 'normal',
    model: 'default',
    thinking: 'default',
    skill: null,
    prompt: '',
    suite: null,
    defaultZone: null,
  }
}

/** 编辑时把已保存值放回表单。 */
function draftFrom(task: Task): TaskInput {
  return {
    name: task.name,
    chatName: task.chatName,
    agent: task.agent,
    taskType: task.taskType,
    model: task.model,
    thinking: task.thinking,
    skill: task.skill,
    prompt: task.prompt,
    suite: task.suite ?? null,
    defaultZone: task.defaultZone ?? null,
    ...(task.cardStyle && { cardStyle: task.cardStyle }),
  }
}

/**
 * Task：`task` 入口中的新增、查看、编辑与删除。
 *
 * Task 由后端持久保存，电脑与手机读取同一份。页面不缓存列表：每次进入 task 入口都重新读取，
 * 保存/删除成功后才用后端返回的完整列表更新界面；保存失败不表示已保存。
 */
export function TasksPanel({ active, editRequest, onEditRequestHandled, detailRequest, onBot, onOrchestrateLaunched }: {
  onOrchestrateLaunched?: (chat: OrchestrateChat) => void
  active: boolean
  editRequest: { id: string } | null
  onEditRequestHandled: () => void
  /** Fresh object per cross-link: discard the draft, refresh saved data, clear filters and reveal details. */
  detailRequest?: { id: string }
  /** Navigate to the sole Bot whose saved task_id references this Task. */
  onBot?: (id: string) => void
}) {
  const [data, setData] = useState<TaskList | null>(null)
  const [loading, setLoading] = useState(false)
  const [listFailure, setListFailure] = useState<string | null>(null)
  const [feedback, setFeedback] = useState<Feedback | null>(null)
  const [dialog, setDialog] = useState<Dialog | null>(null)
  const [draft, setDraft] = useState<TaskInput>(emptyDraft)
  const [previewFace, setPreviewFace] = useState<typeof cardFaces[number]>(cardFaces[0])
  const [zones, setZones] = useState<ZoneRegistration[] | null>(null)
  const [zoneError, setZoneError] = useState<string | null>(null)
  const [formError, setFormError] = useState<string | null>(null)
  const [notice, setNotice] = useState<string | null>(null)
  const [saving, setSaving] = useState(false)
  const [step, setStep] = useState<1 | 2 | 3>(1)
  const [deleting, setDeleting] = useState<string | null>(null)
  const [deleteTarget, setDeleteTarget] = useState<Task | null>(null)
  const deleteDialog = useRef<HTMLDialogElement>(null)
  const editorDialog = useRef<HTMLDialogElement>(null)
  const editorTrigger = useRef<HTMLElement | null>(null)
  const [launchTaskId, setLaunchTaskId] = useState<string | null>(null)
  const [query, setQuery] = useState('')
  const [agentFilter, setAgentFilter] = useState('all')
  const [visibleOnly, setVisibleOnly] = useState(true)
  const [bots, setBots] = useState<Bot[] | null>(null)
  const [botFailure, setBotFailure] = useState<string | null>(null)
  const [botRefresh, setBotRefresh] = useState(0)
  const botsByTask = useMemo(() => indexBotsByTask(bots ?? []), [bots])
  const [view, setView] = useState<'cards' | 'list'>('cards')
  const [detailId, setDetailId] = useState<string | null>(null)
  const cards = view === 'cards' && detailId === null
  const [renameContext, setRenameContext] = useState(0)
  const targetDetail = useRef<HTMLDetailsElement>(null)
  const revealDetail = useRef(false)
  const editorRequest = useRef(0)

  useEffect(() => {
    if (dialog === null) return
    let cancelled = false
    setZones(null)
    setZoneError(null)
    void fetchZones().then(result => {
      if (cancelled) return
      if (result.kind === 'ok') setZones(result.zones)
      else setZoneError(result.kind === 'rejected' ? result.message : '无法读取已登记 zone：请求没有得到可用响应。')
    })
    return () => { cancelled = true }
  }, [dialog])

  useEffect(() => {
    if (!active) return
    const controller = new AbortController()
    setBots(null)
    setBotFailure(null)
    void listBots(controller.signal).then(catalog => {
      if (!controller.signal.aborted) setBots(catalog.bots)
    }).catch(error => {
      if (!controller.signal.aborted) setBotFailure(error instanceof Error ? error.message : '共享 Bot 目录读取失败。')
    })
    return () => controller.abort()
  }, [active, botRefresh])

  useEffect(() => {
    if (active) setVisibleOnly(true)
    else setDetailId(null)
  }, [active])

  useEffect(() => {
    if (!detailRequest) return
    setRenameContext(value => value + 1)
    discardDraft()
    setDetailId(null)
    setQuery('')
    setAgentFilter('all')
    setVisibleOnly(false)
    setLoading(true)
    let cancelled = false
    void fetchTasks().then(result => {
      if (cancelled) return
      setLoading(false)
      if (result.kind !== 'ok') {
        setData(null)
        setListFailure(describeFailure(result, '详情读取'))
        return
      }
      setData(result)
      setListFailure(null)
      if (result.tasks.some(task => task.id === detailRequest.id)) {
        revealDetail.current = true
        setDetailId(detailRequest.id)
      } else setFeedback({ kind: 'error', text: missingTaskReason(result, detailRequest.id) ?? '目标 Task 不存在：可能已被删除。' })
    })
    return () => { cancelled = true }
  }, [detailRequest])

  useEffect(() => {
    const element = targetDetail.current
    if (!active || !element || !revealDetail.current) return
    revealDetail.current = false
    element.open = true
    const group = element.closest('.entity-group')
    if (group instanceof HTMLDetailsElement) group.open = true
    element.querySelector('summary')?.focus({ preventScroll: true })
    element.scrollIntoView?.({ block: 'nearest' })
  }, [active, data, detailId, bots])

  function discardDraft() {
    editorRequest.current += 1
    editorTrigger.current = null
    closeDialog()
    setDraft(emptyDraft())
    setLoading(false)
    setStep(1)
    setDeleteTarget(null)
    setLaunchTaskId(null)
    setFeedback(null)
  }

  useEffect(() => {
    const element = editorDialog.current
    if (dialog === null || element === null) return
    element.showModal()
    element.querySelector<HTMLInputElement>('#task-name')?.focus({ preventScroll: true })
    return () => {
      element.close()
      editorTrigger.current?.focus({ preventScroll: true })
    }
  }, [dialog])

  useEffect(() => {
    const element = deleteDialog.current
    if (deleteTarget === null || element === null) return
    // 由原生弹窗聚焦首个按钮；提前 autoFocus 会丢失用于关闭后恢复的触发按钮。
    element.showModal()
    return () => element.close()
  }, [deleteTarget])

  // 进入这个顶层入口时读取后端共享列表；切走时取消尚未落地的读取结果。
  useEffect(() => {
    if (!active) return

    let cancelled = false
    setLoading(true)
    void fetchTasks().then((result) => {
      if (cancelled) return
      setLoading(false)
      if (result.kind === 'ok') {
        setData(result)
        setListFailure(null)
      } else {
        setData(null)
        setListFailure(describeFailure(result, '列表读取'))
      }
    })
    return () => {
      cancelled = true
    }
  }, [active])

  useEffect(() => {
    if (!active || !editRequest) return
    void openEditor(editRequest.id)
    onEditRequestHandled()
  }, [active, editRequest])

  async function openEditor(taskId?: string) {
    const request = ++editorRequest.current
    editorTrigger.current = document.activeElement instanceof HTMLElement ? document.activeElement : null
    setLoading(true)
    const result = await fetchTasks()
    if (request !== editorRequest.current) return
    setLoading(false)
    if (result.kind !== 'ok') {
      setFeedback({ kind: 'error', text: describeFailure(result, '选项读取') })
      return
    }
    setData(result)
    const current = taskId === undefined ? undefined : result.tasks.find((entry) => entry.id === taskId)
    if (taskId !== undefined && !current) {
      setFeedback({ kind: 'error', text: missingTaskReason(result, taskId) ?? '目标 Task 不存在：可能已被删除。' })
      return
    }
    setDialog(current ? { kind: 'edit', id: current.id } : { kind: 'create' })
    setStep(1)
    setDraft(current ? draftFrom(current) : { ...emptyDraft(), agent: result.options.agents[0] })
    setPreviewFace(cardFaces[0])
    setFormError(null)
    setNotice(null)
  }

  function openCreate() { void openEditor() }
  function openEdit(task: Task) { void openEditor(task.id) }

  function closeDialog() {
    setDialog(null)
    setFormError(null)
    setNotice(null)
  }

  function changeType(taskType: TaskInput['taskType']) {
    setDraft((current) => ({ ...current, taskType }))
    setNotice(null)
  }

  function closeDeleteDialog() {
    deleteDialog.current?.close()
    setDeleteTarget(null)
  }

  async function remove(task: Task) {
    closeDeleteDialog()
    setDeleting(task.id)
    setFeedback(null)
    const result = await deleteTask(task.id)
    setDeleting(null)
    if (result.kind === 'ok') {
      setData(result)
      setListFailure(null)
      setFeedback({ kind: 'success', text: `已删除 Task：${task.name}` })
    } else {
      // 删除失败时列表保持此前从后端读到的值。
      setFeedback({ kind: 'error', text: describeFailure(result, '删除') })
    }
  }

  async function renameTask(id: string, name: string) {
    setSaving(true)
    try {
      // Task 没有名称专用接口；先读取最新定义，避免覆盖列表读取后改动的其他字段。
      const latest = await fetchTasks()
      if (latest.kind !== 'ok') throw new Error(describeFailure(latest, '名称读取'))
      const current = latest.tasks.find(task => task.id === id)
      if (!current) throw new Error(missingTaskReason(latest, id) ?? '目标 Task 不存在：可能已被删除。')
      const result = await updateTask(id, { ...draftFrom(current), name })
      if (result.kind !== 'ok') throw new Error(describeFailure(result, '名称保存'))
      setData(result)
      setListFailure(null)
    } finally {
      setSaving(false)
    }
  }

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (dialog === null) return
    if (step !== 3) {
      setStep(step === 1 ? 2 : 3)
      return
    }

    if (blockedSelection) return

    if (draft.name.trim() === '') {
      setFormError('请填写 Task 显示名。')
      return
    }
    if (draft.chatName.trim() === '') {
      setFormError('请填写 chat-name 命名规则。')
      return
    }
    if (/[\r\n]/.test(draft.chatName)) {
      setFormError('chat-name 必须是单行规则：固定文字与占位符不能包含换行。')
      return
    }

    setSaving(true)
    setFormError(null)
    const result =
      dialog.kind === 'create'
        ? await createTask(draft)
        : await updateTask(dialog.id, draft)
    setSaving(false)

    if (result.kind === 'ok') {
      setData(result)
      setListFailure(null)
      setDialog(null)
      setFeedback({ kind: 'success', text: `已保存 Task：${draft.name}` })
    } else {
      // 保存失败不改变列表，也不显示“已保存”。
      setFormError(describeFailure(result, '保存'))
      setFeedback(null)
    }
  }

  const { modelUnavailable, thinkingUnavailable } = data === null
    ? { modelUnavailable: false, thinkingUnavailable: false }
    : modelCompatibility(draft, data.options)
  const suiteState = data ? suiteCompatibility(draft, data.options) : null
  const durable = draft.agent === 'pi-durable'
  const blockedSelection = !!suiteState?.agentMismatch || (durable &&
    (draft.suite != null || draft.skill !== null || modelUnavailable || thinkingUnavailable))
  const selectionErrors = [
    ...(suiteState?.issue ? [suiteState.issue] : []),
    ...(modelUnavailable ? [`model「${draft.model}」不可用`] : []),
    ...(thinkingUnavailable ? [`thinking「${draft.thinking}」不可用`] : []),
    ...(data && skillUnavailable(draft, data.options) ? [`Skill「${draft.skill}」不可用`] : []),
  ]

  async function changeGroup(id: string, group: string | null) {
    const result = await updateTaskGroup(id, group)
    if (result.kind !== 'ok') throw new Error(describeFailure(result, '分组保存'))
    setData(result)
  }

  const groups = useMemo(() => data?.tasks.map(task => task.group) ?? [], [data])
  const busy = saving || deleting !== null
  const normalizedQuery = query.trim().toLocaleLowerCase()
  const visibleTasks = (data?.tasks ?? []).filter(task =>
    (!visibleOnly || (bots !== null && isTaskVisible(botsByTask.get(task.id)))) &&
    (agentFilter === 'all' || task.agent === agentFilter) &&
    (!normalizedQuery || [task.name, task.agent, task.taskType, task.model, task.skill ?? '', task.suite ?? '',
      data?.options.suites?.find(suite => suite.id === task.suite)?.name ?? '']
      .some(value => value.toLocaleLowerCase().includes(normalizedQuery))))

  return (
    <section className="tasks workbench" data-testid="tasks" aria-labelledby="tasks-title">
      <WorkbenchHeading id="tasks-title" title="Task" description="可复用的对话预设，连接 Agent 与场景工具集。">
        <NierButton aria-label={cards ? '切换到列表视图' : '切换到卡片视图'} onClick={() => {
          setDetailId(null)
          setView(cards ? 'list' : 'cards')
        }}>{cards ? '列表视图' : '卡片视图'}</NierButton>
        <NierButton variant="primary" data-testid="task-create-open" disabled={data === null} onClick={openCreate}>新增 Task</NierButton>
      </WorkbenchHeading>

      {data !== null && <div className="work-filters">
        <label>
          <span>搜索 Task</span>
          <input type="search" value={query} onChange={event => setQuery(event.target.value)}
            placeholder="名称、模型或 Suite" />
        </label>
        <label>
          <span>Agent</span>
          <select value={agentFilter} onChange={event => setAgentFilter(event.target.value)}>
            <option value="all">全部 Agent</option>
            {data.options.agents.map(agent => <option key={agent} value={agent}>{data.options.labels?.agents?.[agent] ?? agent}</option>)}
          </select>
        </label>
        <VisibilityFilter entity="Task" matched={visibleTasks.length} total={data.tasks.length}
          visibleOnly={visibleOnly} onVisibilityChange={setVisibleOnly}
          hasOtherFilters={query !== '' || agentFilter !== 'all'}
          clearOtherFilters={() => { setQuery(''); setAgentFilter('all') }} />
      </div>}

      {feedback !== null && (
        <p
          className="zone-feedback"
          data-testid="task-feedback"
          data-kind={feedback.kind}
          role={feedback.kind === 'error' ? 'alert' : 'status'}
        >
          {feedback.text}
        </p>
      )}

      {loading && data === null && (
        <p className="zones__loading" data-testid="task-loading" role="status">
          正在读取 Task……
        </p>
      )}

      {botFailure !== null && <p className="zone-error" role="alert" data-testid="task-bot-error">
        无法读取关联 Bot：{botFailure} <button type="button" className="zone-dialog__cancel" onClick={() => setBotRefresh(value => value + 1)}>重试</button>
      </p>}

      {listFailure !== null && (
        <p className="zone-error" data-testid="task-list-error" role="alert">
          {listFailure}
        </p>
      )}

      {data !== null &&
        (data.tasks.length === 0 ? (
          <p className="zones__empty" data-testid="task-empty">
            {data.issues?.length ? '暂无可用的 Task。' : '尚未保存任何 Task。'}
          </p>
        ) : (
          <div data-testid="task-list">
            {visibleOnly && bots === null && botFailure === null && <p role="status">正在读取关联 Bot……</p>}
            {visibleTasks.length === 0 && (!visibleOnly || bots !== null) && <p className="tasks__empty">没有匹配的 Task。试试其他关键词，或清除筛选。</p>}
            <EntityGroups items={visibleTasks} groupOf={task => task.group} summaryClass="work-option" listClass={cards ? 'task-cards' : 'task-list'}>{task => {
              const linked = botsByTask.get(task.id)
              const canLaunch = bots !== null && task.taskType === 'normal' && isTaskVisible(linked)
              const launch = () => setLaunchTaskId(task.id)
              const actions = <>
                <GroupButton name={task.name} group={task.group} names={groups} disabled={busy} onSave={group => changeGroup(task.id, group)} />
                <NierButton className="task-item__edit" data-testid="task-edit" title="编辑" aria-label="编辑"
                  disabled={busy} onClick={() => openEdit(task)}>
                  {cards ? <svg aria-hidden="true" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.7">
                    <path d="m4 16 13-13 4 4-13 13-5 1 1-5ZM14 6l4 4" />
                  </svg> : '编辑'}
                </NierButton>
                <NierButton variant="danger" className="work-delete" data-testid="task-delete" title="删除" aria-label="删除"
                  disabled={busy} onClick={() => setDeleteTarget(task)}>
                  {cards ? <svg aria-hidden="true" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.7">
                    <path d="M3 6h18M9 6V3h6v3M5 6l1 15h12l1-15M10 10v7m4-7v7" />
                  </svg> : deleting === task.id ? '删除中…' : '删除'}
                </NierButton>
              </>
              if (cards) return <TaskCard key={task.id} task={task} model={modelLabel(task)} thinking={thinkingLabel(task)}
                onLaunch={canLaunch && !busy ? launch : undefined}>{actions}</TaskCard>

              const { issue } = suiteCompatibility(task, data.options)
              return <li
                key={task.id}
                className="task-item"
                data-testid="task-item"
                data-task-id={task.id}
              >
                <div className="task-item__overview">
                  <div className="task-item__identity">
                    <EditableTitle
                      key={`${task.id}:${renameContext}`}
                      value={task.name}
                      label="Task 名称"
                      heading="h2"
                      className="task-item__name"
                      active={active && !loading && dialog === null && deleteTarget === null && launchTaskId === null}
                      disabled={saving || deleting !== null}
                      onSave={name => renameTask(task.id, name)}
                    />
                    <p className="task-item__meta"><span className="task-item__agent">{task.agent}</span><span>{task.taskType === 'manager' ? '流程管理者' : task.taskType === 'chief' ? '需求分流者' : '普通 Task'}</span></p>
                  </div>
                  <div className="task-item__model"><span className="task-item__label">模型 / 思考</span><p>{modelLabel(task)}</p><small>思考：{thinkingLabel(task)}</small></div>
                  <div className="task-item__suite"><span className="task-item__label">Suite</span><p>{suiteLabel(task, data.options)}</p></div>
                  <div className="work-actions task-item__actions">
                    {(() => {
                      const unique = linked?.length === 1 ? linked[0] : null
                      const label = botFailure ? 'Bot 读取失败' : bots === null ? '正在读取 Bot…' : linked && linked.length > 1 ? '关联冲突' : unique ? unique.name : '无关联 Bot'
                      return <NierButton className="task-item__bot" data-testid="task-linked-bot" title={unique ? `打开 Bot：${unique.name}` : label} aria-label={unique ? `打开 Bot：${unique.name}` : label}
                        disabled={bots === null || botFailure !== null || unique === null || !onBot || saving || deleting !== null}
                        onClick={() => { if (unique && onBot) { discardDraft(); onBot(unique.id) } }}><EntityLinkLabel kind="bot" name={label} /></NierButton>
                    })()}
                    {canLaunch && <NierButton className="task-item__launch" data-testid="task-create-chat"
                      disabled={busy} onClick={launch}>发起 Chat</NierButton>}
                    {actions}
                  </div>
                </div>
                {issue && <p className="zone-error" role="alert">{issue}</p>}
                <details className="task-item__details" ref={detailId === task.id ? targetDetail : undefined}>
                  <summary>查看配置与提示词<span aria-hidden="true" /></summary>
                <dl className="task-item__fields">
                  <div><dt>Task 类型</dt><dd>{task.taskType}</dd></div>
                  <div><dt>Suite</dt><dd className="task-item__reference">{suiteLabel(task, data.options)}</dd></div>
                  <div>
                    <dt>chat-name 示例</dt>
                    <dd className="task-item__reference">{renderChatNameExample(task.chatName, task.name, task.agent)}</dd>
                  </div>
                  <div>
                    <dt>agent</dt>
                    <dd>{task.agent}</dd>
                  </div>
                  <div>
                    <dt>model</dt>
                    <dd className="task-item__resource">{modelLabel(task)}</dd>
                  </div>
                  <div>
                    <dt>thinking</dt>
                    <dd>{thinkingLabel(task)}</dd>
                  </div>
                  <div>
                    <dt>Skill</dt>
                    <dd className="task-item__resource">{skillLabel(task)}</dd>
                  </div>
                </dl>
                <pre className="task-item__prompt" data-testid="task-prompt-view">
                  {task.prompt || '未设置固定 prompt。'}
                </pre>
                </details>
              </li>
            }}</EntityGroups>
          </div>
        ))}

      {launchTaskId !== null && <ChatCreationDialog useTaskDefaultZone initialTaskId={launchTaskId} onOrchestrateLaunched={onOrchestrateLaunched} onClose={() => setLaunchTaskId(null)} />}

      {deleteTarget !== null && (
        <dialog
          ref={deleteDialog}
          className="zone-dialog task-delete-dialog"
          data-testid="task-delete-dialog"
          aria-labelledby="task-delete-question"
          onCancel={(event) => {
            event.preventDefault()
            closeDeleteDialog()
          }}
        >
          <h2 id="task-delete-question" className="zone-dialog__title">
            是否删除 Task「{deleteTarget.name}」？
          </h2>
          <div className="zone-dialog__actions">
            <NierButton data-testid="task-delete-cancel" onClick={closeDeleteDialog}>取消</NierButton>
            <NierButton variant="danger-confirm" data-testid="task-delete-confirm" onClick={() => void remove(deleteTarget)}>删除</NierButton>
          </div>
        </dialog>
      )}

      {dialog !== null && data !== null && (
        <dialog ref={editorDialog} className="task-editor-shell" closedby="none"
          aria-label={dialog.kind === 'create' ? '新增 Task' : '编辑 Task'}
          onCancel={event => event.preventDefault()}>
          <form
            className="zone-dialog task-dialog"
            data-testid="task-dialog"
            onSubmit={(event) => void submit(event)}
          >
            <div className="task-dialog-heading">
              <h2 className="zone-dialog__title">{dialog.kind === 'create' ? '新增 Task' : '编辑 Task'}</h2>
              {dialog.kind === 'edit' && (() => { const task = data.tasks.find(item => item.id === dialog.id); return task && <GroupButton name={task.name} group={task.group} names={groups} disabled={saving} onSave={group => changeGroup(task.id, group)} /> })()}
              <p data-testid="task-step" role="status">{step} / 3 · {step === 1 ? 'Task 预设' : step === 2 ? '扩展配置' : '确认保存'}</p>
            </div>
            <ol className="task-steps" aria-label="Task 编辑步骤">
              {['Task 预设', '扩展配置', '确认保存'].map((label, index) => (
                <li className="work-option" key={label} aria-current={step === index + 1 ? 'step' : undefined}>{label}</li>
              ))}
            </ol>

            {selectionErrors.length > 0 && (
              <p className="zone-error" data-testid="task-selection-error" role="alert">
                {selectionErrors.join('；')}；请显式修正选择后再保存或创建。仅查看或切换步骤不会修正已保存 Task。
              </p>
            )}

            {step === 1 && <>
            <section className="task-preview-card" aria-label="Chat 名称实时示例">
              <span className="task-preview-card__label">Chat 名称 · 实时示例</span>
              <output
                className="task-preview"
                data-testid="chat-name-preview"
                aria-live="polite"
              >
                {renderChatNameExample(draft.chatName, draft.name, draft.agent) || '（空规则）'}
              </output>
              <small className="task-preview-card__hint">
                示例 zone：alpha；示例短标识：a7f3c2。发起 Chat 时由后端使用真实值。
              </small>
            </section>

            <div className="task-compose">
              <fieldset className="task-settings">
                <legend>Agent 与 Task 设置</legend>

                <label className="zone-form__label" htmlFor="task-name">
                  Task 显示名
                </label>
                <input
                  id="task-name"
                  className="zone-form__input"
                  data-testid="task-name"
                  type="text"
                  value={draft.name}
                  onChange={(event) =>
                    setDraft((current) => ({ ...current, name: event.target.value }))
                  }
                  autoComplete="off"
                  disabled={saving}
                />
                <p className="task-hint">
                  必填；只是 Task 的显示名，不是新 Chat 的固定名字。
                </p>

                <div className="task-card-styles">
                  {cardFaces.map(face => {
                    const selected = draft.cardStyle?.[face.id] ?? defaultCardStyle[face.id]
                    return <label key={face.id} className="zone-form__label">
                      {face.label}样式
                      <select className="zone-form__input zone-form__select" disabled={saving} value={selected}
                        onFocus={() => setPreviewFace(face)}
                        onChange={event => {
                          const id = event.currentTarget.value
                          setPreviewFace(face)
                          setDraft(current => ({ ...current, cardStyle: { ...current.cardStyle, [face.id]: id } }))
                        }}>
                        {!cardStyles.some(style => style.id === selected) &&
                          <option value={selected} disabled>{selected}（不可用）</option>}
                        {cardStyles.map(style => <option key={style.id} value={style.id}>{style.label}</option>)}
                      </select>
                    </label>
                  })}
                  <figure className="task-card-styles__preview">
                    <TaskCardPreview task={draft} model={modelLabel(draft)} thinking={thinkingLabel(draft)} face={previewFace.id} />
                    <figcaption>{previewFace.label}预览</figcaption>
                  </figure>
                </div>

                <label className="zone-form__label" htmlFor="task-default-zone">默认 zone</label>
                <select id="task-default-zone" data-testid="task-default-zone" className="zone-form__input zone-form__select"
                  value={draft.defaultZone ?? ''} disabled={saving}
                  onChange={event => setDraft(current => ({ ...current, defaultZone: event.target.value || null }))}>
                  <option value="">未配置</option>
                  {draft.defaultZone && !zones?.some(zone => zone.id === draft.defaultZone) &&
                    <option value={draft.defaultZone}>{draft.defaultZone}{zones !== null ? '（未登记）' : ''}</option>}
                  {(zones ?? []).map(zone => <option key={zone.id} value={zone.id}>{zone.id} · {zone.path}</option>)}
                </select>
                <p className="task-hint">仅从 Task 列表发起 Chat 时预选，可在弹窗中更改。未登记的默认 zone 不会被自动清除。</p>
                {zones === null && zoneError === null && <p role="status">正在读取已登记 zone……</p>}
                {zoneError !== null && <p className="zone-error" role="alert">{zoneError}</p>}

                <label className="zone-form__label" htmlFor="task-type">Task 类型</label>
                <select id="task-type" data-testid="task-type" className="zone-form__input zone-form__select"
                  value={draft.taskType} onChange={(event) => changeType(event.target.value as TaskInput['taskType'])} disabled={saving}>
                  <option value="normal">普通（normal）</option>
                  <option value="manager" disabled={draft.agent !== 'pi-durable'}>流程管理者（manager）</option>
                  <option value="chief" disabled={draft.agent !== 'pi-durable'}>需求分流者（chief）</option>
                </select>
                <p className="task-hint">{durable ? 'pi-durable 的 chief 用于人工确认后的 Bot 委派，manager 用于 Map 内部管理会话；普通 Task 用于独立对话。' : '普通 Task 支持独立启动和 Bot 节点绑定；pi/omp 仅保留 normal，chief 与 manager 仅由 pi-durable（chief 入口／Map 管理者）使用。节点角色仅在实际流程执行时加载。'}</p>

                <TaskSelectionControls value={draft} options={data.options} prefix="task" disabled={saving}
                  notice={notice} onNotice={setNotice} onChange={patch => setDraft(current => ({ ...current, ...patch }))} />

                <label className="zone-form__label" htmlFor="task-prompt">
                  固定 prompt（可多行、可为空）
                </label>
                <textarea
                  id="task-prompt"
                  className="zone-form__input task-prompt"
                  data-testid="task-prompt"
                  value={draft.prompt}
                  onChange={(event) =>
                    setDraft((current) => ({ ...current, prompt: event.target.value }))
                  }
                  rows={5}
                  disabled={saving}
                />
              </fieldset>
              <div className="task-compose__primary">
                <ChatNameRuleEditor
                  value={draft.chatName}
                  onChange={(chatName) => setDraft((current) => ({ ...current, chatName }))}
                  disabled={saving}
                />
              </div>
            </div>
            </>}

            {step === 2 && <section aria-label="扩展配置">
              <TaskSuiteControl value={draft} options={data.options} prefix="task" disabled={saving}
                onChange={suite => setDraft(current => ({ ...current, suite }))} />
              <p>Suite 不替代初始 Skill、固定 prompt、模型或命名规则。切换 Agent 不会自动更换 Suite。</p>
              <p>{durable ? 'pi-durable 不支持扩展选择。' : '扩展自动发现：关闭。创建时仅加载对应 Agent 的固定项与所选 Suite 声明。'}</p>
            </section>}

            {step === 3 && <section data-testid="task-summary" aria-label="确认保存摘要">
              <h3>确认保存</h3>
              <dl className="task-item__fields">
                <div><dt>Task 显示名</dt><dd data-testid="summary-name">{draft.name}</dd></div>
                <div><dt>chat-name 命名规则</dt><dd data-testid="summary-chatName">{draft.chatName}</dd></div>
                <div><dt>Chat 名称示例</dt><dd>{renderChatNameExample(draft.chatName, draft.name, draft.agent)}</dd></div>
                <div><dt>Task 类型</dt><dd data-testid="summary-taskType">{draft.taskType}</dd></div>
                {cardFaces.map(face => {
                  const id = draft.cardStyle?.[face.id] ?? defaultCardStyle[face.id]
                  return <div key={face.id}><dt>{face.label}样式</dt><dd>{cardStyles.find(style => style.id === id)?.label ?? `${id}（不可用）`}</dd></div>
                })}
                <div><dt>默认 zone</dt><dd data-testid="summary-defaultZone">{draft.defaultZone ?? '未配置'}</dd></div>
                <div><dt>Suite</dt><dd data-testid="summary-suite">{suiteLabel(draft, data.options)}</dd></div>
                <div><dt>agent</dt><dd data-testid="summary-agent">{data.options.labels?.agents?.[draft.agent] ?? draft.agent}</dd></div>
                <div><dt>model</dt><dd data-testid="summary-model">{data.options.labels?.models?.[draft.model] ?? modelLabel(draft)}</dd></div>
                <div><dt>thinking</dt><dd data-testid="summary-thinking">{thinkingLabel(draft)}</dd></div>
                <div><dt>Skill</dt><dd data-testid="summary-skill">{draft.skill === null ? '无' : (data.options.labels?.skills?.[draft.skill] ?? skillLabel(draft))}</dd></div>
                <div><dt>扩展自动发现</dt><dd data-testid="summary-discovery">关闭</dd></div>
              </dl>
              <h4>固定 prompt</h4>
              <pre className="task-item__prompt" data-testid="summary-prompt">{draft.prompt}</pre>
              <p>仅在点击保存并收到成功确认后更新共享 Task；摘要不表示扩展已实际加载。</p>
            </section>}

            {formError !== null && (
              <p
                className="zone-feedback"
                data-testid="task-form-error"
                data-kind="error"
                role="alert"
              >
                {formError}
              </p>
            )}

            <div className="zone-dialog__actions work-actions">
              <NierButton variant="quiet" data-testid="task-cancel" disabled={saving} onClick={closeDialog}>取消</NierButton>
              {step !== 1 && <NierButton data-testid="task-back" disabled={saving}
                onClick={() => setStep(step === 3 ? 2 : 1)}>上一步</NierButton>}
              {step === 3 ? <NierButton type="submit" variant="primary" data-testid="save-task" disabled={saving || blockedSelection}>
                {saving ? '正在保存……' : '保存'}
              </NierButton> : <NierButton type="submit" variant="primary" data-testid="task-next" disabled={saving}>下一步</NierButton>}
            </div>
          </form>
        </dialog>
      )}
    </section>
  )
}

