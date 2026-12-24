import { useState } from 'react'
import { NierButton } from '../../app/NierButton'
import { checkMap, type MapCheckResult } from '../../controllers/schedulerController'

type Check = { kind: 'checking' } | { kind: 'failed'; message: string } | { kind: 'ready'; result: MapCheckResult }
const locations = { nodeId: '节点', botId: 'Bot', taskId: 'Task', inputId: '输入', outputId: '输出', variableId: '变量' } as const

export function MapCheck({ file }: { file: string }) {
  const [check, setCheck] = useState<Check | null>(null)
  async function inspect() {
    setCheck({ kind: 'checking' })
    try { setCheck({ kind: 'ready', result: await checkMap(file) }) }
    catch (error) { setCheck({ kind: 'failed', message: error instanceof Error ? error.message : 'Map 检查失败。' }) }
  }
  return <>
    <NierButton className="scheduler-check-button" disabled={check?.kind === 'checking'} onClick={inspect}>检查</NierButton>
    {check && <section aria-label="Map 检查结果" aria-live="polite" className="scheduler-map-check">
      {check.kind === 'checking' ? <p role="status">正在检查 {file}……</p>
        : check.kind === 'failed' ? <p role="alert">{check.message}</p> : <>
          <h3>{check.result.valid ? '检查通过' : '检查未通过'} · {file}</h3>
          {!!check.result.issues.length && <ul>{check.result.issues.map((issue, index) => <li key={index} data-severity={issue.severity}>
            <strong>{issue.severity === 'error' ? '错误' : '警告'} · {issue.code}</strong>
            <div>{issue.callChain?.join(' → ') || issue.file || file} · {issue.target}
              {(Object.keys(locations) as (keyof typeof locations)[]).map(key => issue[key] && ` · ${locations[key]} ${issue[key]}`)}
            </div>
            <div>{issue.message}</div>
            {!!issue.sources?.length && <div>相关来源：{issue.sources.join('、')}</div>}
            {issue.suggestion && <div>建议：{issue.suggestion}</div>}
          </li>)}</ul>}
        </>}
    </section>}
  </>
}
