import { sql } from '@payloadcms/db-postgres'
import { afterAll, beforeAll, describe, expect, it, vi } from 'vitest'
import { insightsPage } from '../../src/core/views/insights-page'
import { modelCostView } from '../../src/core/views/model-cost-view'
import { openCoreDb, type CoreDb } from './db'

const gatewayRequests = vi.hoisted(() => vi.fn())
vi.mock('../../src/lib/gateway-usage', () => ({ gatewayRequests, pruneRequestLogs: gatewayRequests }))

let db: CoreDb
const DAY = 86_400_000
const NOW = new Date()
const dayOf = (ago: number): string => new Date(NOW.getTime() - ago * DAY).toISOString().slice(0, 10)
const exec = (query: ReturnType<typeof sql>) => db.payload.db.drizzle.execute(query)

type Row = {
  model: string
  connection?: string | null
  ago: number
  requests: number
  failed?: number
  cost: number | null
}

const ticket = async (acceptedAgo: number | null, rows: Row[], workspace = db.workspace): Promise<number> => {
  const record = await db.fresh(workspace)
  if (acceptedAgo !== null) {
    await exec(sql`
      INSERT INTO "events" ("workspace_id", "record_id", "type", "actor", "data", "created_at", "updated_at")
      VALUES (${workspace}, ${record}, 'result.accepted', 'owner', '{}'::jsonb,
        ${new Date(NOW.getTime() - acceptedAgo * DAY).toISOString()}, now())`)
  }
  const run = (
    await exec(sql`
      INSERT INTO "stage_runs" ("workspace_id", "record_id", "stage", "role", "status", "fingerprint", "attempt",
        "steps", "created_at", "updated_at")
      VALUES (${workspace}, ${record}, 'build', 'builder', 'submitted', ${`fp-${record}`}, 0, '[]'::jsonb, now(), now())
      RETURNING "id"`)
  ).rows[0]?.id
  for (const row of rows) {
    await exec(sql`
      INSERT INTO "run_model_cost" ("workspace_id", "run_id", "model", "connection", "day", "requests",
        "failed", "cost")
      VALUES (${workspace}, ${Number(run)}, ${row.model}, ${row.connection ?? null}, ${dayOf(row.ago)},
        ${row.requests}, ${row.failed ?? 0}, ${row.cost})`)
  }
  return record
}

beforeAll(async () => {
  db = await openCoreDb('core_insights_model_cost')
  await exec(sql`
    INSERT INTO "connections" ("workspace_id", "name", "kind", "slug", "provider", "updated_at", "created_at")
    VALUES (${db.workspace}, 'OpenRouter team', 'llm-provider', 'openrouter', 'openai-compatible', now(), now())`)
  await ticket(2, [
    { model: 'claude-opus-5-5', ago: 2, requests: 10, failed: 1, cost: 1 },
    { model: 'qwen3-coder', connection: 'openrouter', ago: 2, requests: 5, cost: 3 },
  ])
  await ticket(20, [
    { model: 'claude-opus-5-5', ago: 20, requests: 20, failed: 3, cost: 2 },
    { model: 'qwen3-coder', connection: 'openrouter', ago: 20, requests: 4, cost: null },
  ])
  await ticket(null, [{ model: 'claude-opus-5-5', ago: 1, requests: 10, cost: 1 }])
  await ticket(100, [{ model: 'claude-opus-5-5', ago: 100, requests: 99, cost: 50 }])
  await ticket(1, [{ model: 'other-workspace-model', ago: 1, requests: 1, cost: 9 }], db.otherWorkspace)
}, 120_000)
afterAll(async () => {
  await db?.drop()
})

const view = (days: 7 | 30 | 90, product?: number) =>
  modelCostView(db.payload, { workspace: db.workspace, days, now: NOW, ...(product === undefined ? {} : { product }) })

describe('the model cost of a Workspace', () => {
  it('lists each model with provider, runs, requests, failed, cost, cost per accepted ticket per range', async () => {
    const week = await view(7)
    const flat = week.rows.map((r) => [r.model, r.provider, r.connection, r.runs, r.requests, r.failed, r.cost])
    expect(flat).toEqual([
      ['qwen3-coder', 'openai-compatible', 'OpenRouter team', 1, 5, 0, 3],
      ['claude-opus-5-5', 'subscription', null, 2, 20, 1, 2],
    ])
    for (const days of [30, 90] as const) {
      const wide = await view(days)
      const opus = wide.rows.find((r) => r.model === 'claude-opus-5-5')
      const qwen = wide.rows.find((r) => r.model === 'qwen3-coder')
      expect(opus).toMatchObject({ runs: 3, requests: 40, failed: 4, cost: 4, perAccepted: 2, unpriced: false })
      expect(opus?.failedShare).toBeCloseTo(0.1)
      expect(qwen).toMatchObject({ runs: 2, requests: 9, failed: 0, cost: 3, perAccepted: 1.5, unpriced: true })
    }
  })

  it('computes the KPI figures, the daily series and the cost share from the stored rows', async () => {
    const month = await view(30)
    expect(month.total).toBe(7)
    expect(month.accepted).toBe(2)
    expect(month.perAccepted).toBe(3.5)
    expect(month.requests).toBe(49)
    expect(month.failedShare).toBeCloseTo(4 / 49)
    expect(month.top).toMatchObject({ model: 'claude-opus-5-5', cost: 4 })
    expect(month.top?.share).toBeCloseTo(4 / 7)
    const opus = month.rows.find((r) => r.model === 'claude-opus-5-5')
    expect(opus?.series).toHaveLength(31)
    expect(opus?.series.at(-3)).toBe(1)
    expect(opus?.series.at(-2)).toBe(1)
    expect(opus?.series.at(-21)).toBe(2)
    expect(opus?.series.reduce((sum, v) => sum + v, 0)).toBe(4)
    expect(month.rows.map((r) => r.share)).toEqual([4 / 7, 3 / 7])
    expect(month.unpricedRequests).toBe(4)
    expect(month.hasUnpriced).toBe(true)
    expect(opus?.unpricedRequests).toBe(0)
    expect(month.rows.find((r) => r.model === 'qwen3-coder')?.unpricedRequests).toBe(4)
  })

  it('tracks an unpriced-only model explicitly without a share', async () => {
    const other = await db.fresh(db.workspace)
    const run = (
      await exec(sql`
        INSERT INTO "stage_runs" ("workspace_id", "record_id", "stage", "role", "status", "fingerprint",
          "attempt", "steps", "created_at", "updated_at")
        VALUES (${db.workspace}, ${other}, 'build', 'builder', 'submitted', ${`fp-${other}`}, 0, '[]'::jsonb,
          now(), now())
        RETURNING "id"`)
    ).rows[0]?.id
    await exec(sql`
      INSERT INTO "run_model_cost" ("workspace_id", "run_id", "model", "connection", "day", "requests",
        "failed", "cost")
      VALUES (${db.workspace}, ${Number(run)}, 'unpriced-only', null, ${dayOf(1)}, 50, 0, null)`)
    const month = await view(30, db.product)
    const row = month.rows.find((r) => r.model === 'unpriced-only')
    expect(row).toMatchObject({ cost: null, unpriced: true, unpricedRequests: 50, share: null })
    expect(month.unpricedRequests).toBe(54)
    expect(month.total).toBe(7)
    expect(month.top?.model).toBe('claude-opus-5-5')
    await exec(sql`DELETE FROM "run_model_cost" WHERE "run_id" = ${Number(run)}`)
  })

  it('leaves out other Workspaces and rows older than the range, and filters by Product', async () => {
    expect((await view(90)).total).toBe(7)
    expect((await view(30, db.product)).total).toBe(7)
    expect((await view(30, 999_999)).rows).toEqual([])
  })

  it('shows an empty view without rows', async () => {
    const empty = await modelCostView(db.payload, { workspace: db.otherWorkspace + 1000, days: 30, now: NOW })
    expect(empty).toMatchObject({
      rows: [],
      total: 0,
      accepted: 0,
      perAccepted: null,
      unpricedRequests: 0,
      hasUnpriced: false,
      failedShare: null,
      top: null,
    })
  })
})

describe('opening Insights', () => {
  const countQueries = async (run: () => Promise<unknown>): Promise<number> => {
    const drizzle = db.payload.db.drizzle
    const original = drizzle.execute.bind(drizzle)
    let count = 0
    drizzle.execute = (query: Parameters<typeof original>[0]) => {
      count++
      return original(query)
    }
    try {
      await run()
    } finally {
      drizzle.execute = original
    }
    return count
  }

  it('reads only the app database with two queries however many models there are', async () => {
    const models = (count: number): Row[] =>
      Array.from({ length: count }, (_, i) => ({ model: `bulk-${count}-${i}`, ago: 3, requests: 2, cost: 0.5 }))
    const modelQueries = () => countQueries(() => view(30))
    const page = () => insightsPage(db.payload, { workspace: db.workspace, days: 30, now: NOW })
    const pageQueries = () => countQueries(page)
    await ticket(3, models(2))
    const fewModel = await modelQueries()
    const fewPage = await pageQueries()
    await ticket(3, models(20))
    expect(await modelQueries()).toBe(fewModel)
    expect(await pageQueries()).toBe(fewPage)
    expect(fewModel).toBe(2)
    expect((await view(30)).rows).toHaveLength(24)
    expect(gatewayRequests).not.toHaveBeenCalled()
  })
})
