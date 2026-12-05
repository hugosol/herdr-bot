import { expect } from '@playwright/test'
import { postWorkflowFixture, type E2EServer } from './support'

export async function launchNativeMap(server: E2EServer, file: string, input: object) {
  const previewResponse = await postWorkflowFixture(server, `/api/scheduler/maps/${encodeURIComponent(file)}/launch-preview`, input)
  expect(previewResponse.status, await previewResponse.clone().text()).toBe(200)
  const preview = await previewResponse.json()
  const committed = await postWorkflowFixture(server, `/api/workflow/launches/${encodeURIComponent(preview.previewId)}/commit`, { approved: true })
  expect(committed.ok, await committed.clone().text()).toBe(true)
  const target = await committed.json()
  expect(target.kind).toBe('native')
  const detail = await fetch(`${server.baseURL}/api/workflow/runs/${encodeURIComponent(target.runId)}`)
  expect(detail.ok, await detail.clone().text()).toBe(true)
  return detail.json()
}
