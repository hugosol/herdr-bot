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
import { LaunchStages } from './LaunchStages'
import { listBots } from '../controllers/botController'
import { fetchTasks, missingTaskReason, type Task, type TaskOptions, type TaskSelection } from '../controllers/taskController'
import { modelCompatibility } from '../tasks/TaskModelControls'
import { indexBotsByTask, isTaskVisible } from '../tasks/taskVisibility'
import { TaskSelectionControls, TaskSuiteControl, skillUnavailable, suiteCompatibility } from '../tasks/TaskSelectionControls'
import { fetchZones, type ZoneRegistration } from '../controllers/zoneController'
import { NierButton } from '../app/NierButton'
import { useGroupRefresh } from '../app/entityGroups'
import { ChatComposer, ChatPrompt, chatTaskSelection } from './ChatLaunchFields'
import { LaunchPicker, rememberLaunch } from './LaunchPicker'
import { useChatFieldHighlight } from './useChatFieldHighlight'

const LAUNCH_STAGES = {
  starting: { label: '正在启动', step: 1 },
  initializing: { label: '正在初始化输入', step: 2 },
  submitting: { label: '正在提交初始指示', step: 3 },
}

function LaunchProgress({ creation }: { creation: ChatCreation | null }) {
  const stage = creation?.stage
  if (stage === 'failed') return null
  const complete = stage === 'succeeded'
  const { label, step } = stage === undefined ? { label: '正在提交创建请求', step: undefined }
    : complete
      ? { label: creation?.inputSubmitted ? '创建成功，初始指示已提交' : '创建成功，无需发送初始指示', step: 4 }
      : LAUNCH_STAGES[stage]
  return (
    <div className="chat-stage" data-kind={complete ? 'success' : 'pending'}>
      <span role="status" data-testid={complete ? 'chat-create-success' : 'chat-create-stage'}>{label}</span>
      <progress aria-label="创建进度" aria-valuetext={label} value={step} max={4} />
    </div>
  )
}

const FAILURE_STAGE_LABELS: Record<string, string> = {
  tab: '准备终端',
  start: '启动 agent',
  submit: '提交初始指示',
}

/**
 * 失败后的现场说明。
 *
 * 明确被拒绝与超时/无法确认是两种不同事实：只有前者能说提交失败；后者只能说明投递结果
 * 未确认，不能表述成确定未发送。已经取得的对象保留，页面不提供自动重发或清理。
 */
function failureOutcomeText(creation: ChatCreation): string | null {
  const failure = creation.failure
  if (failure === undefined) {
    return '本次创建没有完成；无法确认后续动作是否发生，不会自动重试。'
  }
  switch (failure.stage) {
    case 'workspace':
      return null
    case 'tab':
    case 'start':
      return (creation.agentStartOutcome === 'not_started'
        ? '请检查宿主配置与终端状态。'
        : creation.chatId ? '请在原生终端继续。' : '请先检查终端和 connect-bot 扩展，避免重复启动。') +
        '初始指示尚未提交；不会自动重发。'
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
 * 后端提供真实命名上下文；快捷标题只替换显示编号，不修改 Task。确认后页面轮询同一次创建：只有后端确认目标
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
  // Capture sources before the first available Task and its defaults are auto-selected.
  const [prefilled, setPrefilled] = useState(() => ({
    zone: Boolean(zone || initialCwd || (useTaskDefaultZone && taskId)),
    task: Boolean(taskId),
    suite: Boolean(history?.suite || taskId),
  }))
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
  const [skillArgs, setSkillArgs] = useState(history?.skillArgs ?? '')
  const [input, setInput] = useState(history?.input ?? '')
  const [sendInitialMessage, setSendInitialMessage] = useState(history?.sendInitialMessage !== false)
  const zoneInitialized = useRef(rerun !== undefined)
  const [title, setTitle] = useState(history?.quickTitle ?? '')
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
  const fields = useRef<HTMLDivElement>(null)
  useChatFieldHighlight(fields)

  useLayoutEffect(() => {
    const element = dialog.current!
    // Start on a non-editable region instead of invoking the mobile keyboard.
    element.querySelector('h2')!.setAttribute('autofocus', '')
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
        setLoadError(startingTaskId && result.issues?.length && !result.tasks.some(task => task.id === startingTaskId)
          ? missingTaskReason(result, startingTaskId) : null)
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
  }, [groupRevision, chief, orchestrateOnly, allowOrchestrate, startingTaskId])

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
  const suiteState = selection && options ? suiteCompatibility(selection, options) : null
  const suiteIssue = suiteState?.issue ?? null
  const compatible = compatibility !== null && !agentIssue && !modelIssue && !skillIssue && suiteIssue === null

  useEffect(() => setNotice(null), [taskId])

  const optionPanel = useRef<HTMLDetailsElement>(null)
  useLayoutEffect(() => {
    if (!compatible && optionPanel.current) optionPanel.current.open = true
  }, [compatible, taskId, agentIssue, modelIssue, skillIssue, suiteIssue])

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
    const suiteChanged = (next.suite ?? null) !== suite
    if (prefilled.suite && suiteChanged) setPrefilled(current => ({ ...current, suite: false }))
    if (next.agent !== agent || suiteChanged) {
      previewSequence.current++
      setPreview(null)
    }
    setOverride(current => ({ ...current, ...patch }))
  }

  useEffect(() => {
    if (creation?.stage === 'succeeded') rememberLaunch(creation.taskId, zone)
  }, [creation, zone])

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

  const quickTitle = title.trim() || undefined
  const prefix = preview ? `[${preview.taskName}] ${preview.zoneName} · ` : ''
  const suffix = quickTitle ?? preview?.chatNo ?? ''
  const name = prefix + suffix
  const validName = !/[\r\n]/.test(name)

  const placementFailed = creation?.stage === 'failed' && (creation.failure?.stage === 'workspace' ||
    creation.failure?.stage === 'tab' && creation.agentStartOutcome === 'not_started')
  const failureOutcome = creation?.stage === 'failed' ? failureOutcomeText(creation) : null
  const running = creation !== null && creation.stage !== 'succeeded' && creation.stage !== 'failed'
  const finished = creation !== null && !running && !placementFailed
  const disabled = submitting || running || finished
  const canSubmit = validZone && compatible && preview !== null && validName && !previewing && !disabled

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!canSubmit || preview === null || selection === undefined) return

    body.current?.focus({ preventScroll: true })
    setCreation(null)
    setSubmitting(true)
    setRequestError(null)
    setObservationError(null)
    const initialMessage = sendInitialMessage ? { input } : { input: '', sendInitialMessage: false }
    if (durable && onOrchestrateLaunched) {
      const result = await launchOrchestrateChat({
        zoneId: zone, taskId: preview.taskId, chatNo: preview.chatNo, expectedName: name,
        quickTitle, ...initialMessage, model: selection.model, thinking: selection.thinking,
        ...(selectedTask?.taskType === 'chief' ? { purpose: 'chief' as const } : {}),
      })
      if (result.kind === 'ok' && !result.value.initialInputFailure) rememberLaunch(preview.taskId, zone)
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
      quickTitle,
      ...initialMessage,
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
      // 仅刷新预览上下文，保留快捷标题。
      setPreview(null)
      setPreviewRevision((revision) => revision + 1)
    }
  }

  return createPortal(
    <dialog
      ref={dialog}
      className="zone-modal--native chat-modal"
      data-testid="chat-creation-dialog"
      aria-label={zone ? `从 ${zone} 发起 Chat` : '发起 Chat'}
      closedby="none"
      onCancel={event => event.preventDefault()}
    >
      <form className="zone-dialog nier-sheet nier-form nier-dialog chat-dialog" onSubmit={event => void submit(event)}>
        <header className="zone-dialog__title">
          <h2 className="chat-name-preview" tabIndex={-1} data-testid="chat-name-preview" aria-live="polite"
            data-state={previewing ? 'loading' : preview === null ? 'unavailable' : 'ready'}>
            {preview ? <>{prefix}<span className="nier-title-readable">{suffix}</span></>
              : previewing ? '正在生成名称……'
              : previewError ? '名称暂不可用'
              : zoneUnavailable || (selection && !compatible) ? '请先修正本次选择'
              : !taskId ? '选择 Task 后显示' : '选择 zone 后显示'}
          </h2>
          <input aria-label="快捷标题" data-testid="chat-quick-title" className="chat-quick-title" type="text"
            value={title} placeholder={preview?.chatNo ?? '快捷标题（可选）'} disabled={disabled}
            onChange={event => setTitle(event.target.value)} onBlur={() => setTitle(title.trim())}
            onKeyDown={event => {
              if (event.key === 'Enter' && !event.nativeEvent.isComposing) {
                event.preventDefault()
                event.currentTarget.blur()
              }
            }} />
          <span className="chat-title-hint">快捷标题（可选）</span>
        </header>
        <div className="chat-dialog__scroll" ref={body} role="region" aria-label="发起设置与结果" tabIndex={-1}>
          <div className="chat-dialog__body" ref={fields}>
            {preview !== null && !previewing && !validName && (
              <p className="zone-feedback" role="alert">名称必须是非空单行文字。</p>
            )}
            {rerun && <p>重新发起来源：{rerun.agentType} · <code>{rerun.sessionId}</code>。不继承原 workflow 执行。</p>}
            {retroSelector !== undefined && <dl className="chat-result" aria-label="复盘记录">
              <div><dt>原生会话</dt><dd>{retroSelector.agentType} · <code>{retroSelector.sessionId}</code></dd></div>
              {retro !== undefined && <>
                <div><dt>历史目录</dt><dd>{retro.cwd ?? '未记录'}</dd></div>
                {retro.sessionFile && <div><dt>原生会话文件</dt><dd>{retro.sessionFile}</dd></div>}
              </>}
            </dl>}

            <LaunchPicker kind="zone" value={zone} items={zones} disabled={disabled} prefilled={prefilled.zone && !!zone} onChange={value => {
              zoneInitialized.current = true
              if (value === zone) return
              if (prefilled.zone) setPrefilled(current => ({ ...current, zone: false }))
              previewSequence.current++
              setPreview(null)
              setZone(value)
            }} />
            {zones === null && zoneError === null && <p role="status">正在读取已登记 zone……</p>}
            {zones?.length === 0 && <p>尚未登记 zone。</p>}
            {zoneUnavailable && <p className="zone-feedback" role="alert">zone「{zone}」不可用，请选择已登记 zone。</p>}
            {initialCwd !== undefined && zones !== null && !validZone && <p role="status">历史目录未唯一匹配已登记 zone，请选择。</p>}
            {zoneError !== null && <p className="zone-feedback" role="alert">{zoneError}</p>}

            <LaunchPicker kind="task" items={tasks} value={taskId} prefilled={prefilled.task && !!taskId}
              disabled={disabled} onChange={next => {
                if (next === taskId) return
                if (prefilled.task || prefilled.suite) setPrefilled(current => ({ ...current, task: false, suite: false }))
                // Orchestrate follows the selected Task even when the zone list arrives later.
                if (useTaskDefaultZone) zoneInitialized.current = !orchestrateOnly || zones !== null
                previewSequence.current++
                setPreview(null)
                if (rerun === undefined || taskId !== '') {
                  setOverride({})
                  setSkillArgs('')
                }
                if (orchestrateOnly) {
                  const defaultZone = tasks?.find(task => task.id === next)?.defaultZone
                  setZone(zones?.find(entry => entry.id === defaultZone)?.id ?? '')
                }
                setTaskId(next)
              }} />

            {tasks !== null && !selectedTask && !loadError && startingTaskId && !tasks.some(task => task.id === startingTaskId) && <p role="status">{rerun === undefined ? '默认' : '来源'} Task「{startingTaskId}」不存在或不可选，请选择。</p>}
            {tasks !== null && !selectedTask && rerun !== undefined && startingTaskId === '' && <p role="status">历史记录未保存来源 Task，请选择。</p>}
            {tasks !== null && !selectedTask && history === undefined && rerun !== undefined && tasks.some(task => task.id === startingTaskId) &&
              <p role="status">来源 Task「{startingTaskId}」已记录，但没有可靠发起选项；请为本次发起选择 Task。</p>}

            <span id="chat-mode-label" className="zone-form__label">发起模式</span>
            <div className="chat-mode" role="radiogroup" aria-labelledby="chat-mode-label">
              <label><input type="radio" name="launch-mode" checked={sendInitialMessage} disabled={disabled}
                onChange={() => setSendInitialMessage(true)} />启动并发送</label>
              <label><input type="radio" name="launch-mode" checked={!sendInitialMessage} disabled={disabled}
                onChange={() => setSendInitialMessage(false)} />仅启动</label>
            </div>
            {sendInitialMessage ? <ChatComposer id="chat-input" value={input} disabled={disabled} onChange={setInput}
              label={retroSelector ? '补充复盘要求（可为空）' : '补充说明'} />
              : <p className="zone-dialog__hint">仅启动会话并加载环境，等待用户输入。</p>}

            {selection && options && <details className="chat-settings" ref={optionPanel}>
              <summary aria-label="发起选项">
                <span>发起选项</span>
                <span className="chat-summary">
                  <span>
                    <span><small>agent</small>{options.labels?.agents?.[selection.agent] ?? selection.agent}</span>
                    <span><small>模型</small>{options.labels?.models?.[selection.model] ?? (selection.model === 'default' ? '默认' : selection.model)}</span>
                    <span><small>思考</small>{selection.thinking === 'default' ? '默认' : selection.thinking}</span>
                  </span>
                  <span>
                    <span data-prefilled={prefilled.suite && !!suite || undefined}><small>Suite</small>{suiteState?.suite?.name ?? suite ?? '无'}</span>
                    {sendInitialMessage && <span><small>Skill</small>{selection.skill ? options.labels?.skills?.[selection.skill] ?? '/' + selection.skill : '无'}</span>}
                  </span>
                </span>
              </summary>
              <div className="chat-options">
                <TaskSuiteControl value={selection} options={options} prefix="chat" disabled={disabled} prefilled={prefilled.suite && !!suite}
                  onChange={suite => changeSelection({ suite })} />
                <TaskSelectionControls value={selection} options={{ ...options, agents: durable ? ['pi-durable'] : options.agents.filter(agent => agent !== 'pi-durable') }} prefix="chat" disabled={disabled}
                  showSkill={sendInitialMessage} notice={notice} onNotice={setNotice} onChange={changeSelection} />
              </div>
              {sendInitialMessage && selection.skill && !durable && (
                <details key={selection.skill}>
                  <summary>Skill 参数{skillArgs && <span>已填写</span>}</summary>
                  <textarea aria-label="Skill 参数" id="chat-skill-args" className="zone-form__input chat-input" rows={2} disabled={disabled}
                    value={skillArgs} onChange={event => setSkillArgs(event.target.value)} />
                </details>
              )}
              {agentIssue && <p className="zone-feedback" role="alert">agent「{agent}」不可用，请显式修正本次选择。</p>}
              {modelIssue && <p className="zone-feedback" role="alert">{durable && selection.model === 'default'
                ? 'pi-durable 必须选择明确的模型。' : '模型或思考级别不可用，请显式修正本次选择。'}</p>}
              {skillIssue && <p className="zone-feedback" role="alert">初始 Skill 不可用，请显式修正本次选择。</p>}
            </details>}

            {sendInitialMessage && taskPrompt !== undefined && <ChatPrompt value={taskPrompt} />}

            {!selectedTask && loadError !== null && (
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
                <LaunchStages creation={creation} />
              </dl>
            )}

            {creation?.stage === 'failed' && (
              <div
                className="zone-feedback"
                data-testid="chat-create-failure"
                data-kind="error"
                role="alert"
              >
                <p>
                  {creation.chatId ? 'Chat 已接入' : creation.admissionTimedOut ? 'Chat 接入超时' : '创建失败'}
                  {creation.failure?.stage !== 'workspace' && <>（{creation.chatId && creation.failure?.stage === 'start' ? '输入初始化' : FAILURE_STAGE_LABELS[creation.failure?.stage ?? ''] ?? '未知阶段'}）</>}：
                  {creation.failure?.message ?? '后端没有给出可读说明。'}
                </p>
                {failureOutcome && <p>{failureOutcome}</p>}
              </div>
            )}
          </div>
        </div>
        {observationError === null && (submitting || creation !== null) && <LaunchProgress creation={creation} />}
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
