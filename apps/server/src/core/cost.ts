export type RunLink = { kind: 'session'; session: string } | { kind: 'run' }
export type CostRun = { id: number; link: RunLink; claimedAt: Date; endedAt: Date }

export type GatewayRequest = {
  at: Date
  cost: number | null
  inputTokens: number
  outputTokens: number
  session: string | null
  run: string | null
  model: string | null
  failed: boolean
}

export type ModelMeasure = {
  model: string
  connection: string | null
  requests: number
  failed: number
  costUsd: number | null
  inputTokens: number
  outputTokens: number
}

export type Measured = { costUsd: number | null; inputTokens: number; outputTokens: number; models: ModelMeasure[] }

const WORKSPACE_MODEL = /^ws-[^/]+\/([^/]+)\/(.+)$/
const SUBSCRIPTION_MODEL = /^sub\/(.+)$/

export const splitModel = (name: string | null): { model: string; connection: string | null } => {
  if (name === null || name === '') return { model: 'unknown', connection: null }
  const workspace = WORKSPACE_MODEL.exec(name)
  if (workspace?.[1] && workspace[2]) return { model: workspace[2], connection: workspace[1] }
  return { model: SUBSCRIPTION_MODEL.exec(name)?.[1] ?? name, connection: null }
}

const EMPTY_MODEL = { requests: 0, failed: 0, costUsd: 0 as number | null, inputTokens: 0, outputTokens: 0 }

const holds = (run: CostRun, session: string, at: number): boolean =>
  run.link.kind === 'session' &&
  run.link.session === session &&
  run.claimedAt.getTime() <= at &&
  at < run.endedAt.getTime()

const holders = (runs: CostRun[], request: GatewayRequest): CostRun[] => {
  if (request.run !== null) return runs.filter((run) => run.link.kind === 'run' && String(run.id) === request.run)
  if (request.session === null) return []
  const session = request.session
  return runs.filter((run) => holds(run, session, request.at.getTime()))
}

const addRequest = (row: ModelMeasure, request: GatewayRequest, share: number): ModelMeasure => {
  const unpriced = request.cost === null && !request.failed
  return {
    ...row,
    requests: row.requests + share,
    failed: row.failed + (request.failed ? share : 0),
    costUsd: unpriced || row.costUsd === null ? null : row.costUsd + (request.cost ?? 0) * share,
    inputTokens: row.inputTokens + request.inputTokens * share,
    outputTokens: row.outputTokens + request.outputTokens * share,
  }
}

const sum = (models: ModelMeasure[], pick: (row: ModelMeasure) => number): number =>
  models.reduce((total, row) => total + pick(row), 0)

const measuredOf = (models: ModelMeasure[]): Measured => ({
  costUsd: models.some((row) => row.costUsd === null) ? null : sum(models, (row) => row.costUsd ?? 0),
  inputTokens: sum(models, (row) => row.inputTokens),
  outputTokens: sum(models, (row) => row.outputTokens),
  models,
})

export const attribute = (runs: CostRun[], requests: GatewayRequest[]): Map<number, Measured> => {
  const perRun = new Map<number, Map<string, ModelMeasure>>()
  for (const request of requests) {
    const held = holders(runs, request)
    const { model, connection } = splitModel(request.model)
    const key = `${connection ?? ''}/${model}`
    for (const run of held) {
      const models = perRun.get(run.id) ?? new Map<string, ModelMeasure>()
      const row = models.get(key) ?? { model, connection, ...EMPTY_MODEL }
      perRun.set(run.id, models.set(key, addRequest(row, request, 1 / held.length)))
    }
  }
  return new Map([...perRun].map(([id, models]) => [id, measuredOf([...models.values()])]))
}

export const outsideRuns = (runs: CostRun[], requests: GatewayRequest[]): Map<string, number> => {
  const days = new Map<string, number>()
  for (const request of requests) {
    if (request.run !== null || request.session === null || request.cost === null) continue
    if (holders(runs, request).length > 0) continue
    const day = request.at.toISOString().slice(0, 10)
    days.set(day, (days.get(day) ?? 0) + request.cost)
  }
  return days
}
