import { useLayoutEffect, useRef, useState } from 'react'
import { NierButton } from '../app/NierButton'
import { BOT_TARGETS } from '../controllers/botController'
import { describeCron, parseCron } from './cronSchedule'
import { OnceTime } from './TriggerCatalog'
import { mapName, taskName, type CallBot, type Trigger, type TriggerCondition, type TriggerFile, type TriggerMetadata } from './triggerModel'

async function copy(text: string) {
  if (navigator.clipboard) return navigator.clipboard.writeText(text)
  // Plain HTTP on the LAN does not expose the asynchronous Clipboard API.
  const previous = document.activeElement
  const field = document.createElement('textarea')
  field.value = text
  field.style.cssText = 'position:fixed;inset:0;opacity:0;pointer-events:none'
  document.body.append(field)
  try {
    field.select()
    if (!document.execCommand('copy')) throw new Error('copy failed')
  } finally {
    field.remove()
    if (previous instanceof HTMLElement) previous.focus({ preventScroll: true })
  }
}

function CopyButton({ label, text }: { label: string; text: string }) {
  const [result, setResult] = useState('')
  return <NierButton variant="quiet" className="trigger-copy" aria-label={`复制${label}`} title={`复制${label}`}
    onClick={() => void copy(text).then(() => setResult('已复制'), () => setResult('复制失败'))} onBlur={() => setResult('')}>
    <svg aria-hidden="true" viewBox="0 0 24 24"><rect x="8" y="8" width="12" height="13" rx="2"/><path d="M15 5V4a1 1 0 0 0-1-1H5a2 2 0 0 0-2 2v9a1 1 0 0 0 1 1h1"/></svg>
    <span role="status">{result}</span>
  </NierButton>
}

export function RuleId({ id, showText }: { id: string; showText: boolean }) {
  return <span className="trigger-id">{showText && <><span>ID：</span><code>{id}</code></>}<CopyButton label="规则 ID" text={id} /></span>
}

function TextValue({ label, text }: { label: string; text: string }) {
  const body = useRef<HTMLParagraphElement>(null)
  const [expanded, setExpanded] = useState(false)
  const [long, setLong] = useState(false)
  useLayoutEffect(() => {
    const element = body.current!
    const multiline = /^(?:[^\n]*\n){6}/.test(text)
    const measure = () => setLong(multiline || element.scrollHeight > Math.ceil(6 * parseFloat(getComputedStyle(element).lineHeight)))
    measure()
    if (typeof ResizeObserver === 'undefined') return
    const observer = new ResizeObserver(measure)
    observer.observe(element)
    return () => observer.disconnect()
  }, [text])
  return <div className="trigger-text">
    <div className="trigger-text-label">{label}{text && <CopyButton label={label} text={text} />}</div>
    <p className="trigger-input-text" ref={body} data-expanded={expanded}>{text || '（空文本）'}</p>
    {long && <NierButton variant="quiet" aria-expanded={expanded} onClick={() => setExpanded(!expanded)}>{expanded ? '收起' : '展开全文'}</NierButton>}
  </div>
}

function Timing({ condition }: { condition: TriggerCondition }) {
  if (condition.type === 'startup') return <p className="trigger-lead">服务启动时</p>
  if (condition.type === 'once') {
    const offset = condition.at.match(/(?:[zZ]|[+-]\d\d:\d\d)$/)?.[0]
    return <p className="trigger-lead"><OnceTime key={condition.at} at={condition.at} /><small>UTC{offset?.toUpperCase() === 'Z' ? '' : offset}</small></p>
  }
  const schedule = parseCron(condition.expression)
  return <p className="trigger-lead">{schedule.kind === 'raw' ? <code>{schedule.expression}</code> : describeCron(schedule)}
    <small>{condition.time_zone}</small></p>
}

function Files({ files }: { files: TriggerFile[] }) {
  if (!files.length) return null
  return <dl className="trigger-fields trigger-bindings">{files.map(file => <div key={file.id}>
    <dt>文件输入 {file.id}</dt><dd>{file.dock_id} · <code>{file.path}</code></dd>
  </div>)}</dl>
}

function BotDetails({ action, metadata }: { action: CallBot; metadata: TriggerMetadata | null }) {
  const { snapshot, bot_id } = action
  const bot = metadata?.bots.get(bot_id)
  const launch = snapshot.type === 'task' ? snapshot.launch : null
  const sending = launch?.sendInitialMessage !== false
  return <>
    <div className="trigger-bot-title"><span>调用 Bot</span>
      <strong>{bot?.name || bot_id}{metadata && !bot && '（不可用）'}</strong>
      <span className="trigger-kind">{BOT_TARGETS.find(target => target.kind === snapshot.type)?.name}</span>
    </div>
    <dl className="trigger-fields">
      {snapshot.type === 'task' && <div><dt>目标 Task</dt><dd>{taskName(snapshot.task_id, metadata)}</dd></div>}
      {snapshot.type === 'map' && <div><dt>目标 Map</dt><dd>{mapName(snapshot.map_file, metadata)}</dd></div>}
      {snapshot.type === 'script' && <div><dt>脚本</dt><dd><code>{snapshot.script}</code></dd></div>}
      {snapshot.type !== 'map' && <div><dt>Dock</dt><dd>{snapshot.dock_id}</dd></div>}
      {launch && <>
        <div><dt>Harness</dt><dd>{launch.harness}</dd></div>
        <div><dt>发起模式</dt><dd>{sending ? '启动并发送' : '仅启动，不发送初始指示'}</dd></div>
      </>}
    </dl>
    {sending && <TextValue label={snapshot.type === 'map' ? '本次要求' : '初始输入'} text={snapshot.input} />}
    {snapshot.type === 'map' && Object.entries(snapshot.parameters ?? {}).map(([id, text]) => <TextValue key={id} label={`文本输入 ${id}`} text={text} />)}
    {snapshot.type === 'map' && <Files files={snapshot.file_inputs} />}
    {snapshot.type === 'script' && snapshot.file_inputs.length > 0 && <p>文件输入：{snapshot.file_inputs.map(file => file.id).join('、')}</p>}
    {(snapshot.type !== 'script' || snapshot.file_inputs.length > 0) && <details className="trigger-disclosure">
      <summary>详细发起配置</summary>
      {launch && <>
        <dl className="trigger-fields">
          <div><dt>模型</dt><dd>{launch.model}</dd></div>
          <div><dt>思考级别</dt><dd>{launch.thinking}</dd></div>
          {launch.harness !== 'pi-durable' && <>
            <div><dt>Suite</dt><dd>{launch.suite ?? '不选 Suite'}</dd></div>
            {sending && <div><dt>初始 Skill</dt><dd>{launch.skill ?? '无'}</dd></div>}
          </>}
        </dl>
        {sending && <TextValue label="Task 固定指示" text={launch.prompt} />}
      </>}
      {snapshot.type === 'map' ? <dl className="trigger-fields">
        <div><dt>管理者 Task</dt><dd>{taskName(snapshot.manager_task_id, metadata)}</dd></div>
        <div><dt>管理者 Dock</dt><dd>{snapshot.dock_id}</dd></div>
      </dl> : sending && <Files files={snapshot.file_inputs} />}
    </details>}
  </>
}

export function TriggerDetails({ trigger, metadata }: { trigger: Trigger; metadata: TriggerMetadata | null }) {
  const { condition, action } = trigger
  if (trigger.invalid || !condition || !action) return <p className="dock-error" role="alert">配置无效</p>
  return <>
    <section className="trigger-section" aria-label="触发条件">
      <h3>触发条件</h3>
      <Timing condition={condition} />
    </section>
    <section className="trigger-section" aria-label="动作">
      <h3>动作</h3>
      {action.type === 'call_bot' ? <BotDetails action={action} metadata={metadata} /> : <>
        <p className="trigger-lead">向当前 chief 发送消息</p>
        <TextValue label="消息正文" text={action.input} />
      </>}
    </section>
  </>
}
