/** 非 Task 场景只需响应首页的两项只读目录请求。 */
export function emptyTaskCatalog(input: RequestInfo | URL, init?: RequestInit): Response | undefined {
  if ((init?.method ?? 'GET') !== 'GET') return
  switch (String(input)) {
    case '/api/tasks':
      return Response.json({ tasks: [], options: { harnesses: ['omp'], models: ['default'], thinking: { omp: { default: [] } }, skills: [], suites: [] } })
    case '/api/scheduler/bots':
      return Response.json({ bots: [] })
  }
}
