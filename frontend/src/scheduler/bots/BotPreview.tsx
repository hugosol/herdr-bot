import { useState, type ReactNode } from 'react'
import type { Bot } from '../../controllers/botController'
import { EditableTitle } from '../../app/EditableTitle'
import { NierButton } from '../../app/NierButton'

type Props = {
  bot: Bot
  target: ReactNode
  groupControl: ReactNode
  actions: ReactNode
  active: boolean
  disabled: boolean
  onToggleVisibility: () => Promise<void>
  onRename: (name: string) => Promise<void>
}

export function BotPreview({ bot, target, groupControl, actions, active, disabled, onToggleVisibility, onRename }: Props) {
  const [raw, setRaw] = useState(false)
  function field(key: 'when' | 'description' | 'input_rule' | 'output_rule') {
    return <div className="bot-field">
      <h4>{key}</h4>
      <section aria-label={key}><pre className="scheduler-text scheduler-prose">{bot[key]}</pre></section>
      {!bot[key] && <p role="status">当前 {key}：空文本</p>}
    </div>
  }

  return <>
    <EditableTitle value={bot.name} label="Bot 名称" heading="h3" className="scheduler-text" active={active} disabled={disabled} onSave={onRename} />
    <p className="scheduler-filename scheduler-reference">{bot.id}</p>
    <div className="bot-metadata">
      {target}
      <div className="bot-group">{groupControl}<span>{bot.group ?? '未分组'}</span></div>
      <button type="button" className="scheduler-bot-visibility" aria-pressed={bot.visible} disabled={disabled || !active}
        title={`visible: ${bot.visible} · 点击切换并保存`} onClick={() => void onToggleVisibility()}>
        <span className="scheduler-bot-visibility-square" aria-hidden="true" />对 chief 可见（visible）<span aria-hidden="true">{String(bot.visible)}</span>
      </button>
    </div>
    {raw ? <pre className="bot-raw" aria-label="Bot 原始定义">{JSON.stringify(bot, null, 2)}</pre> : <div className="bot-fields">
      <div>{field('when')}{field('input_rule')}{field('output_rule')}</div>
      {field('description')}
    </div>}
    <div className="bot-preview-actions work-actions">
      <NierButton variant="quiet" aria-pressed={raw} onClick={() => setRaw(!raw)}>{raw ? '返回能力说明' : '查看 JSON'}</NierButton>
      {actions}
    </div>
  </>
}
