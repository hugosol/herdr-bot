import { useLayoutEffect, useState } from 'react'
import { loadMapRules, type WorkflowMap } from '../../controllers/schedulerController'


async function readDefinition(file: string) {
  const { revision, ...rules } = await loadMapRules(file)
  if (revision.file !== file) throw new Error('读取的 Map 与发起目标不一致。')
  const { title, description, nodes } = JSON.parse(revision.original)
  const map: WorkflowMap = { ...rules, title, description: description ?? '', nodes }
  return { map, source: revision.original }
}

type Definition = { map: WorkflowMap; source: string; previous?: string }

export function useLaunchDefinition(file: string, active: boolean, revision: number) {
  const [definition, setDefinition] = useState<Definition>()
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState<string>()
  useLayoutEffect(() => {
    if (!active) return
    let current = true
    setLoading(true)
    setError(undefined)
    void readDefinition(file).then(next => {
      if (!current) return
      setDefinition(last => last?.source === next.source ? last : { ...next, previous: last?.source })
      setLoading(false)
    }, failure => {
      if (!current) return
      setError(failure instanceof Error ? failure.message : '无法读取 Map 定义。')
      setLoading(false)
    })
    return () => { current = false }
  }, [active, file, revision])
  return { definition, loading, error }
}

