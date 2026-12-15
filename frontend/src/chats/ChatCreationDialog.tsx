import { useEffect, useLayoutEffect, useRef, useState, type FormEvent } from 'react'
import { createPortal } from 'react-dom'

import {
  createChat,
  fetchChatCreation,
  launchOrchestrateChat,
  type OrchestrateChat,
  previewChat,
  type ChatCreation,
  type ChatPreview,
  type NativeSessionRecord,
  type NativeRecordSelector,
} from '../controllers/chatController'
import { listBots } from '../controllers/botController'
import { fetchTasks, type Task, type TaskOptions, type TaskSelection } from '../controllers/taskController'
import { modelCompatibility } from '../tasks/TaskModelControls'
import { indexBotsByTask, isTaskVisible } from '../tasks/taskVisibility'
import { TaskSelectionControls, TaskSuiteControl, skillUnavailable, suiteCompatibility } from '../tasks/TaskSelectionControls'
import { fetchZones, type ZoneRegistration } from '../controllers/zoneController'
import { NierButton } from '../app/NierButton'
import { GroupOptions, useGroupRefresh } from '../app/entityGroups'
import { renderChatNameExample } from '../tasks/chatNaming'
import { ChatInitialMessageField, ChatInputField, ChatNameRuleField, ChatPrompt, ChatWorkspaceField, ChatZoneField, chatTaskSelection, type WorkspaceTarget } from './ChatLaunchFields'

const STAGE_LABELS = {
  starting: '正在启动',
  initializing: '正在初始化输入',
  submitting: '正在提交初始指示',
}

const FAILURE_STAGE_LABELS: Record<string, string> = {
  workspace: '查找 Workspace',
  tab: '新建 Tab',
  start: '启动 agent',
  submit: '提交初始指示',
}

/**
 * 失败后的现场说明。
 *
 * 明确被拒绝与超时/无法确认是两种不同事实：只有前者能说提交失败；后者只能说明投递结果
 * 未确认，不能表述成确定未发送。已经取得的对象保留，页面不提供自动重发或清理。
 */
function failureOutcomeText(creation: ChatCreation): string {
  const failure = creation.failure
  if (failure === undefined) {
    return '本次创建没有完成；无法确认后续动作是否发生，不会自动重试。'
  }
  switch (failure.stage) {
    case 'workspace':
      return '本次没有新建 Tab，也没有启动 agent；不会自动重试或改换 Workspace。已保留表单，可直接再次创建，也可改选 Workspace 后创建。'
    case 'tab':
      return '没有继续启动 agent；已经产生的对象如果存在会保留，不会自动删除或重建。'
    case 'start':
      return '已取得的目标保留供检查。初始指示尚未提交；不会自动重发。'
    case 'submit':
      if (creation.inputOutcome === 'rejected') return '接收端已拒绝初始指示，不会自动重发。'
      return creation.inputOutcome === 'not-submitted'
        ? '现场已存在：初始指示未提交，不会自动重发。'
        : '现场已存在：agent 已就绪；初始指示的投递结果未确认，可能已发送；不会自动重发。'
  }
  return '本次创建没有完成；不会自动重试。'
}

/**
 * 从 zone、Task 或历史会话发起 Chat 的共享弹窗；选择只影响本次启动。
 *
 * 后端提供真实命名上下文；本次规则可在本地编辑预览，不修改 Task。确认后页面轮询同一次创建：只有后端确认目标
 * 就绪且有内容的初始指示提交成功，才显示“创建成功，初始指示已提交”；无初始内容则显示等待用户输入。
 * 成功与失败都留在弹窗里，由用户关闭，
 * 不自动切换会话列表。
 */
export function ChatCreationDialog({ chief = false, zone: initialZone = chief ? 'default/bot-playground' : '', initialTaskId = chief ? 'durable-chief-bot' : '', useTaskDefaultZone = false, orchestrateOnly = false, retro, rerun, onClose, onOrchestrateLaunched }: { useTaskDefaultZone?: boolean; orchestrateOnly?: boolean; onOrchestrateLaunched?: (chat: OrchestrateChat) => void; chief?: boolean; zone?: string; initialTaskId?: string; retro?: { selector: NativeRecordSelector; cwd: string | null; sessionFile?: string }; rerun?: NativeSessionRecord; onClose: () => void }) {
  const allowOrchestrate = onOrchestrateLaunched !== undefined && !retro && !rerun
  const history = rerun?.launchOptions
  const startingTaskId = rerun === undefined ? initialTaskId : rerun.sourceTaskId ?? ''
  const retroSelector = retro?.selector ?? history?.retro ?? undefined
  const initialCwd = retro?.cwd
  const groupRevision = useGroupRefresh()
  const [tasks, setTasks] = useState<Task[] | null>(null)
  const [taskChoice, setTaskId] = useState<string | null>(rerun === undefined && startingTaskId === '' ? null
    : rerun !== undefined && history === undefined ? '' : startingTaskId)
  const taskId = taskChoice ?? ''
  const [zone, setZone] = useState(history?.zoneId ?? initialZone)
  const [zones, setZones] = useState<ZoneRegistration[] | null>(null)
  const [zoneError, setZoneError] = useState<string | null>(null)
  const [options, setOptions] = useState<TaskOptions | null>(null)
  const [override, setOverride] = useState<Partial<TaskSelection> & { prompt?: string }>(() => {
    const { model, thinking, skill, prompt } = history?.trigger ?? {}
    return {
      ...(history?.agent != null && { agent: history.agent }),
      ...(history?.suite !== undefined && { suite: history.suite }),
      ...(model != null && { model }),
      ...(thinking != null && { thinking }),
      ...(skill !== undefined && { skill }),
      ...(prompt != null && { prompt }),
    }
  })
  const [notice, setNotice] = useState<string | null>(null)
  const [workspaceTarget, setWorkspaceTarget] = useState<WorkspaceTarget>(history?.workspaceTarget ?? 'current')
  const [skillArgs, setSkillArgs] = useState(history?.skillArgs ?? '')
  const [input, setInput] = useState(history?.input ?? '')
  const [sendInitialMessage, setSendInitialMessage] = useState(history?.sendInitialMessage !== false)
  const zoneInitialized = useRef(rerun !== undefined)
  const [nameRule, setChatNameRule] = useState<string | null>(history?.chatNameRule ?? null)
  const [loadError, setLoadError] = useState<string | null>(null)
  const [preview, setPreview] = useState<ChatPreview | null>(null)
  const [previewing, setPreviewing] = useState(false)
  const [previewError, setPreviewError] = useState<string | null>(null)
  const [previewRevision, setPreviewRevision] = useState(0)
  const [submitting, setSubmitting] = useState(false)
  const [creation, setCreation] = useState<ChatCreation | null>(null)
  const [requestError, setRequestError] = useState<string | null>(null)
  const [observationError, setObservationError] = useState<string | null>(null)
  const previewSequence = useRef(0)
  const dialog = useRef<HTMLDialogElement>(null)
  const body = useRef<HTMLDivElement>(null)

  useLayoutEffect(() => {
    const element = dialog.current!
    element.showModal()
    // Close before React removes the dialog so the browser restores its opener.
    return () => element.close()
  }, [])

  useEffect(() => {
    const viewport = window.visualViewport
    const element = dialog.current!
    if (!viewport) return
    const fitKeyboard = () => {
      if (viewport.scale !== 1) return
      element.style.setProperty('--chat-height', viewport.height + 'px')
      element.style.setProperty('--chat-top', viewport.offsetTop + 'px')
      const focused = document.activeElement
      if (focused && body.current?.contains(focused) && focused !== body.current) {
        focused.scrollIntoView({ block: 'nearest' })
      }
    }
    fitKeyboard()
    viewport.addEventListener('resize', fitKeyboard)
    viewport.addEventListener('scroll', fitKeyboard)
    return () => {
      viewport.removeEventListener('resize', fitKeyboard)
      viewport.removeEventListener('scroll', fitKeyboard)
    }
  }, [])

  // Long failures must start at the explanation, not at the end of the diagnostic.
  useEffect(() => {
    const panel = body.current
    if (!panel || !(creation || requestError || observationError || loadError || previewError)) return
    const alert = panel.querySelector('[role="alert"]')
    if (alert) alert.scrollIntoView?.({ block: 'start' })
    else panel.scrollTop = panel.scrollHeight
  }, [creation?.stage, requestError, observationError, loadError, previewError])

  // 弹窗打开时读取后端共享 Task；没有 Task 时明确说明，而不是让确认按钮假装可用。
  useEffect(() => {
    let cancelled = false
    void Promise.all([fetchTasks(), listBots()]).then(([result, catalog]) => {
      if (cancelled) return
      if (result.kind === 'ok') {
        const botsByTask = indexBotsByTask(catalog.bots)
        const available = result.tasks.filter(task =>
          (chief
            ? task.taskType === 'chief' && task.agent === 'pi-durable'
            : task.taskType === 'normal' && (task.agent === 'pi-durable' ? allowOrchestrate : !orchestrateOnly)) &&
          (chief || isTaskVisible(botsByTask.get(task.id))),
        )
        setTasks(available)
        setOptions(result.options)
        setTaskId(current => {
          if (current === null) return available[0]?.id ?? null
          return available.some(task => task.id === current) ? current : ''
        })
        setLoadError(null)
      } else {
        setTasks(null)
        setLoadError(
          result.kind === 'rejected'
            ? result.message
            : '无法读取 Task：请求没有得到可用响应。',
        )
      }
    }).catch((error: unknown) => {
      if (cancelled) return
      setTasks(null)
      setLoadError(error instanceof Error ? error.message : '无法读取 Bot 目录。')
    })
    return () => {
      cancelled = true
    }
  }, [groupRevision, chief, orchestrateOnly, allowOrchestrate])

  useEffect(() => {
    let cancelled = false
    setZones(null)
    setZoneError(null)
    void fetchZones().then(result => {
      if (cancelled) return
      if (result.kind === 'ok') {
        setZones(result.zones)
      }
      else setZoneError(result.kind === 'rejected' ? result.message : '无法读取已登记 zone：请求没有得到可用响应。')
    })
    return () => { cancelled = true }
  }, [groupRevision])

  useEffect(() => {
    if (zoneInitialized.current || zones === null || (useTaskDefaultZone && (tasks === null || taskChoice === null))) return
    zoneInitialized.current = true
    if (initialCwd) {
      // Windows directory spelling may differ in case, separators or trailing slash.
      const directoryKey = (value: string) => value.replace(/\\/g, '/').replace(/\/+$/, '').toLowerCase()
      const matches = zones.filter(entry => directoryKey(entry.path) === directoryKey(initialCwd))
      setZone(matches.length === 1 ? matches[0].id : '')
    } else if (useTaskDefaultZone && !initialZone) {
      const defaultZone = tasks?.find(task => task.id === taskId)?.defaultZone
      setZone(zones.find(entry => entry.id === defaultZone)?.id ?? '')
    }
  }, [zones, tasks, initialCwd, initialZone, taskChoice, taskId, useTaskDefaultZone])

  const selectedTask = tasks?.find(task => task.id === taskId)
  const selection = selectedTask && chatTaskSelection(selectedTask, override)
  const taskPrompt = override.prompt ?? selectedTask?.prompt
  const agent = selection?.agent
  const durable = agent === 'pi-durable'
  const suite = selection?.suite ?? null
  const validZone = zones?.some(entry => entry.id === zone) ?? false
  const zoneUnavailable = zones !== null && zone !== '' && !validZone
  const agentIssue = agent !== undefined && options !== null && !options.agents.includes(agent)
  const compatibility = selection && options ? modelCompatibility(selection, options) : null
  const modelIssue = compatibility?.modelUnavailable || compatibility?.thinkingUnavailable || (durable && selection?.model === 'default')
  const skillIssue = sendInitialMessage && selection && options && skillUnavailable(selection, options)
  const suiteIssue = selection && options ? suiteCompatibility(selection, options).issue : null
  const compatible = compatibility !== null && !agentIssue && !modelIssue && !skillIssue && suiteIssue === null

  useEffect(() => setNotice(null), [taskId])

  // 每次选择变化先作废旧请求；名称编辑不触发请求。
  useEffect(() => {
    const sequence = ++previewSequence.current
    setPreview(null)
    setPreviewError(null)
    if (!validZone || agent === undefined || !compatible) {
      setPreviewing(false)
      return
    }
    setPreviewing(true)
    void previewChat({ zone, taskId, agent, suite }).then((result) => {
      if (previewSequence.current !== sequence) return
      setPreviewing(false)
      if (result.kind === 'ok') {
        setPreview(result.value)
        setChatNameRule(current => current ?? result.value.chatNameRule)
      } else {
        setPreview(null)
        setPreviewError(
          result.kind === 'rejected'
            ? result.message
            : '无法确认本次 Chat 名称：请求没有得到可用响应。',
        )
      }
    })
    return () => { previewSequence.current++ }
  }, [zone, taskId, validZone, selectedTask, agent, suite, compatible, previewRevision])

  function changeSelection(patch: Partial<TaskSelection>) {
    if (!selection) return
    const next = { ...selection, ...patch }
    if (next.skill !== selection.skill) setSkillArgs('')
    if (next.agent !== agent || (next.suite ?? null) !== suite) {
      previewSequence.current++
      setPreview(null)
    }
    setOverride(current => ({ ...current, ...patch }))
  }

  // 已接受的创建由后端继续；页面只观察同一次创建，直到成功或失败。
  useEffect(() => {
    if (creation === null || creation.stage === 'succeeded' || creation.stage === 'failed') {
      return
    }
    let cancelled = false
    const timer = setTimeout(() => {
      void fetchChatCreation(creation.id).then((result) => {
        if (cancelled) return
        if (result.kind === 'ok') {
          setCreation(result.value)
        } else {
          setObservationError(
            result.kind === 'rejected'
              ? result.message
              : '无法确认创建状态：请求没有得到可用响应。',
          )
        }
      })
    }, 250)
    return () => {
      cancelled = true
      clearTimeout(timer)
    }
  }, [creation])

  const chatNameRule = nameRule ?? ''
  const name = preview === null ? '' : renderChatNameExample(
    chatNameRule,
    preview.taskName,
    preview.agent,
    { zoneName: preview.zoneName, chatNo: preview.chatNo },
  )
  const validName = chatNameRule.trim() !== '' && !/[\r\n]/.test(chatNameRule) &&
    name.trim() !== '' && !/[\r\n]/.test(name)

  const workspaceFailed = creation?.stage === 'failed' && creation.failure?.stage === 'workspace'
  const running = creation !== null && creation.stage !== 'succeeded' && creation.stage !== 'failed'
  const finished = creation !== null && !running && !workspaceFailed
  const disabled = submitting || running || finished
  const canSubmit = validZone && compatible && preview !== null && validName && !previewing && !disabled

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!canSubmit || preview === null || selection === undefined) return

    body.current?.focus({ preventScroll: true })
    setSubmitting(true)
    setRequestError(null)
    setObservationError(null)
    const initialMessage = sendInitialMessage ? { input } : { input: '', sendInitialMessage: false }
    if (durable && onOrchestrateLaunched) {
      const result = await launchOrchestrateChat({
        zoneId: zone, taskId: preview.taskId, chatNo: preview.chatNo, expectedName: name,
        chatNameRule, ...initialMessage, model: selection.model, thinking: selection.thinking, prompt: override.prompt,
        ...(selectedTask?.taskType === 'chief' ? { purpose: 'chief' as const } : {}),
      })
      // A dismissed launch continues on the server; its reply must not close a newer dialog.
      if (!dialog.current) return
      setSubmitting(false)
      if (result.kind === 'ok') {
        onOrchestrateLaunched(result.value)
        onClose()
      } else {
        setRequestError(result.kind === 'rejected' ? result.message : '无法确认 Orchestrate Chat 已初始化；不会自动重试。')
      }
      return
    }
    const result = await createChat({
      zone,
      taskId: preview.taskId,
      chatNo: preview.chatNo,
      expectedName: name,
      chatNameRule,
      ...initialMessage,
      workspaceTarget,
      agent: selection.agent,
      suite,
      model: selection.model,
      thinking: selection.thinking,
      skill: selection.skill,
      ...(selection.skill && skillArgs && { skillArgs }),
      prompt: override.prompt,
      retro: retroSelector,
    })
    setSubmitting(false)
    if (result.kind === 'ok') {
      setCreation(result.value)
    } else {
      setRequestError(
        result.kind === 'rejected'
          ? result.message
          : '无法确认创建请求结果：请求没有得到可用响应。',
      )
      // 预览可能已过期（Task 被编辑）：丢弃旧名称，重新从后端取一次。
      setPreview(null)
      setChatNameRule(null)
      setPreviewRevision((revision) => revision + 1)
    }
  }

  return createPortal(
    <dialog
      ref={dialog}
      className="zone-modal--native chat-modal"
      data-testid="chat-creation-dialog"
      aria-label={zone ? `从 ${zone} 发起 Chat` : '发起 Chat'}
      onCancel={event => { event.preventDefault(); onClose() }}
    >
      <form className="zone-dialog nier-sheet nier-form nier-dialog chat-dialog" onSubmit={event => void submit(event)}>
        <h2 className="zone-dialog__title">发起 Chat</h2>
        <div className="chat-dialog__body" ref={body} role="region" aria-label="发起设置与结果" tabIndex={0}>
          {rerun && <p>重新发起来源：{rerun.agentType} · <code>{rerun.sessionId}</code>。不继承原 workflow 执行。</p>}
          {retroSelector !== undefined && <dl className="chat-result" aria-label="复盘记录">
            <div><dt>原生会话</dt><dd>{retroSelector.agentType} · <code>{retroSelector.sessionId}</code></dd></div>
            {retro !== undefined && <>
              <div><dt>历史目录</dt><dd>{retro.cwd ?? '未记录'}</dd></div>
              {retro.sessionFile && <div><dt>原生会话文件</dt><dd>{retro.sessionFile}</dd></div>}
            </>}
          </dl>}
          {durable || orchestrateOnly ? <p className="zone-dialog__hint">pi-durable 在所选 zone 启动对话，按 Task 角色加载固定能力，不使用 Suite 或初始 Skill。外部节点仍由 herdr-bot 发起。</p> : <p className="zone-dialog__hint">
            新 Chat 会在 Herdr 中新建独立 Tab；默认使用服务端配置，当前按 zone 目录名匹配。
            无论选择哪项，都以所选 zone 的目录作为工作目录。
            启动时按当前 Suite 配置加载资源，关闭扩展自动发现。启动前不检查 Suite 的外部路径，可在 Suite 页面单独检查配置。
          </p>}

          <ChatZoneField id="chat-zone" value={zone} zones={zones} disabled={disabled} onChange={value => {
            zoneInitialized.current = true
            if (value === zone) return
            previewSequence.current++
            setPreview(null)
            setZone(value)
          }} />
          {zones === null && zoneError === null && <p role="status">正在读取已登记 zone……</p>}
          {zones?.length === 0 && <p>尚未登记 zone。</p>}
          {zoneUnavailable && <p className="zone-feedback" role="alert">zone「{zone}」不可用，请选择已登记 zone。</p>}
          {initialCwd !== undefined && zones !== null && !validZone && <p role="status">历史目录未唯一匹配已登记 zone，请选择。</p>}
          {zoneError !== null && <p className="zone-feedback" role="alert">{zoneError}</p>}

          <label className="zone-form__label" htmlFor="task">
            Task
          </label>
          <select
            id="task"
            className="zone-form__input zone-form__select"
            data-testid="task"
            value={taskId}
            onChange={event => {
              if (event.target.value === taskId) return
              // Orchestrate follows the selected Task even when the zone list arrives later.
              if (useTaskDefaultZone) zoneInitialized.current = !orchestrateOnly || zones !== null
              previewSequence.current++
              setPreview(null)
              if (rerun === undefined || taskId !== '') {
                setChatNameRule(null)
                setOverride({})
                setSkillArgs('')
              }
              const next = event.target.value
              if (orchestrateOnly) {
                const defaultZone = tasks?.find(task => task.id === next)?.defaultZone
                setZone(zones?.find(entry => entry.id === defaultZone)?.id ?? '')
              }
              setTaskId(next)
            }}
            disabled={tasks === null || disabled}
          >
            {tasks === null && <option value="">正在读取 Task……</option>}
            {tasks !== null && <option value="">{tasks.length === 0 ? '没有可用的 Task' : '请选择 Task'}</option>}
            {<GroupOptions items={tasks ?? []} groupOf={task => task.group}>{(task) => (
              <option key={task.id} value={task.id}>
                {task.name}（{task.agent}）
              </option>
            )}</GroupOptions>}
          </select>
          <ChatInitialMessageField value={sendInitialMessage} disabled={disabled} onChange={setSendInitialMessage} />
          {sendInitialMessage && taskPrompt !== undefined && (durable
            ? <ChatPrompt id="chat-prompt" value={taskPrompt} disabled={disabled} onChange={prompt => setOverride(current => ({ ...current, prompt }))} />
            : <ChatPrompt value={taskPrompt} />)}

          {tasks !== null && !selectedTask && startingTaskId && !tasks.some(task => task.id === startingTaskId) && <p role="status">{rerun === undefined ? '默认' : '来源'} Task「{startingTaskId}」不存在或不可选，请选择。</p>}
          {tasks !== null && !selectedTask && rerun !== undefined && startingTaskId === '' && <p role="status">历史记录未保存来源 Task，请选择。</p>}
          {tasks !== null && !selectedTask && history === undefined && rerun !== undefined && tasks.some(task => task.id === startingTaskId) &&
            <p role="status">来源 Task「{startingTaskId}」已记录，但没有可靠发起选项；请为本次发起选择 Task。</p>}

          {selection && options && <>
            <TaskSelectionControls value={selection} options={{ ...options, agents: durable ? ['pi-durable'] : options.agents.filter(agent => agent !== 'pi-durable') }} prefix="chat" disabled={disabled}
              showSkill={sendInitialMessage} notice={notice} onNotice={setNotice} onChange={changeSelection} />
            {sendInitialMessage && selection.skill && !durable && <>
              <label className="zone-form__label" htmlFor="chat-skill-args">Skill 参数</label>
              <textarea id="chat-skill-args" className="zone-form__input chat-input" rows={2} disabled={disabled}
                value={skillArgs} onChange={event => setSkillArgs(event.target.value)} />
            </>}
            <TaskSuiteControl value={selection} options={options} prefix="chat" disabled={disabled}
              onChange={suite => changeSelection({ suite })} />
            <p className="zone-dialog__hint">这些选择仅用于本次 Chat，不修改 Task 配置。</p>
            {agentIssue && <p className="zone-feedback" role="alert">agent「{agent}」不可用，请显式修正本次选择。</p>}
            {modelIssue && <p className="zone-feedback" role="alert">{durable && selection.model === 'default'
              ? 'pi-durable 必须选择明确的模型。' : '模型或思考级别不可用，请显式修正本次选择。'}</p>}
            {skillIssue && <p className="zone-feedback" role="alert">初始 Skill 不可用，请显式修正本次选择。</p>}
          </>}

          {!durable && !orchestrateOnly && <ChatWorkspaceField id="chat-workspace-target" value={workspaceTarget} disabled={disabled} onChange={setWorkspaceTarget} />}
          {sendInitialMessage && <ChatInputField id="chat-input" value={input} disabled={disabled} onChange={setInput} retro={retroSelector !== undefined} />}
          <ChatNameRuleField id="chat-name-rule" value={chatNameRule} onChange={setChatNameRule}
            disabled={preview === null || previewing || disabled}
            hint="可修改固定文字，保留的占位符会自动转换；仅影响本次创建，不修改 Task。" />
          <span className="zone-form__label">最终名称预览</span>
          <output
            className="chat-name-preview"
            data-testid="chat-name-preview"
            aria-live="polite"
            data-state={previewing ? 'loading' : preview === null ? 'unavailable' : 'ready'}
          >
            {previewing
              ? '正在生成名称……'
              : preview !== null
                ? name || '请输入名称规则'
                : previewError !== null
                  ? '名称暂不可用'
                  : zoneUnavailable || (selection && !compatible)
                    ? '请先修正本次选择'
                    : '选择 Task 后显示'}
          </output>
          {preview !== null && !previewing && !validName && (
            <p className="zone-feedback" role="alert">名称必须是非空单行文字。</p>
          )}

          {loadError !== null && (
            <p className="zone-feedback" data-testid="chat-load-error" data-kind="error" role="alert">
              {loadError}
            </p>
          )}
          {previewError !== null && (
            <p className="zone-feedback" data-testid="chat-preview-error" data-kind="error" role="alert">
              {previewError}
            </p>
          )}
          {requestError !== null && (
            <p className="zone-feedback" data-testid="chat-request-error" data-kind="error" role="alert">
              {requestError}
            </p>
          )}
          {observationError !== null && (
            <p
              className="zone-feedback"
              data-testid="chat-observation-error"
              data-kind="error"
              role="alert"
            >
              {observationError}
            </p>
          )}

          {creation !== null && creation.stage !== 'succeeded' && creation.stage !== 'failed' && (
            <p className="chat-stage" data-testid="chat-create-stage" role="status">
              {STAGE_LABELS[creation.stage]}
            </p>
          )}

          {creation !== null && (
            <dl className="chat-result" data-testid="chat-result">
              <div>
                <dt>Chat</dt>
                <dd data-testid="chat-result-name">{creation.name}</dd>
              </div>
              <div>
                <dt>zone</dt>
                <dd data-testid="chat-result-zone">{creation.zone}</dd>
              </div>
              <div>
                <dt>启动</dt>
                <dd>{creation.agentStartOutcome === 'started' ? 'agent 已启动'
                  : creation.agentStartOutcome === 'not_started' ? 'agent 未启动' : 'agent 启动未确认'}</dd>
              </div>
              <div><dt>接入</dt><dd>{creation.chatId ? 'Chat 已接入' : 'Chat 接入未确认'}</dd></div>
              <div><dt>初始指示</dt><dd>{creation.inputSubmitted ? '初始指示已提交'
                : creation.inputOutcome === 'unknown' ? '初始指示投递结果未确认'
                : creation.inputOutcome === 'rejected' ? '初始指示被拒绝'
                : creation.inputOutcome === 'not-submitted' ? '初始指示未提交'
                : creation.stage === 'succeeded' ? '无需发送初始指示' : '初始指示尚无提交确认'}</dd></div>
              {creation.workspace !== undefined && (
                <div>
                  <dt>选定的 Herdr {creation.workspace.kind}</dt>
                  <dd>{creation.workspace.label}（{creation.workspace.id}）</dd>
                </div>
              )}
              {creation.workspace?.degradation !== undefined && (
                <div>
                  <dt>位置回退</dt>
                  <dd>{creation.workspace.degradation.reason} {creation.workspace.degradation.strategy}</dd>
                </div>
              )}
              {creation.tabId !== undefined && (
                <div>
                  <dt>Herdr Tab</dt>
                  <dd data-testid="chat-result-tab">{creation.tabId}</dd>
                </div>
              )}
              {creation.paneId !== undefined && (
                <div>
                  <dt>Herdr Pane</dt>
                  <dd data-testid="chat-result-pane">{creation.paneId}</dd>
                </div>
              )}
              {creation.agentName !== undefined && (
                <div>
                  <dt>agent 控制别名</dt>
                  <dd data-testid="chat-result-agent">{creation.agentName}</dd>
                </div>
              )}
            </dl>
          )}

          {creation?.stage === 'succeeded' && (
            <p
              className="zone-feedback"
              data-testid="chat-create-success"
              data-kind="success"
              role="status"
            >
              {creation.inputSubmitted ? '创建成功，初始指示已提交' : '创建成功，无需发送初始指示'}
            </p>
          )}

          {creation?.stage === 'failed' && (
            <div
              className="zone-feedback"
              data-testid="chat-create-failure"
              data-kind="error"
              role="alert"
            >
              <p>
                创建失败（{FAILURE_STAGE_LABELS[creation.failure?.stage ?? ''] ?? '未知阶段'}）：
                {creation.failure?.message ?? '后端没有给出可读说明。'}
              </p>
              <p>{failureOutcomeText(creation)}</p>
            </div>
          )}
        </div>
        <div className="zone-dialog__actions">
          <NierButton
            type="button"
            className="zone-dialog__cancel"
            data-testid="chat-create-close"
            onClick={onClose}
          >
            关闭
          </NierButton>
          <NierButton
            type="submit"
            variant="primary"
            data-testid="chat-create-submit"
            disabled={!canSubmit}
          >
            {submitting ? '正在提交……' : sendInitialMessage ? '创建' : '仅启动'}
          </NierButton>
        </div>
      </form>
    </dialog>,
    document.body,
  )
}
