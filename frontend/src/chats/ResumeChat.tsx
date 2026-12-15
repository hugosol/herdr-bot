import { useState } from 'react'
import { NierButton } from '../app/NierButton'
import { resumeChat, type ChatResumeResult, type NativeRecordSelector } from '../controllers/chatController'

export function ResumeChat({ record, disabled = false }: { record: NativeRecordSelector; disabled?: boolean }) {
  const [pending, setPending] = useState(false)
  const [result, setResult] = useState<ChatResumeResult | null>(null)
  async function resume() {
    if (pending || disabled) return
    setPending(true)
    setResult(null)
    try {
      setResult(await resumeChat(record))
    } catch {
      setResult({ failed: true, message: '无法获取恢复结果，请先检查 Herdr，避免重复启动。' })
    } finally { setPending(false) }
  }
  return <>
    <NierButton className="history-resume" disabled={pending || disabled} onClick={() => void resume()}>{pending ? '正在恢复…' : 'Resume'}</NierButton>
    {result?.stages && <p>{result.stages}</p>}
    {result && <p role={result.failed ? 'alert' : 'status'}>{result.message}</p>}
  </>
}
