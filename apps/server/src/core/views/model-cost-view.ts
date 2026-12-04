import { sql } from '@payloadcms/db-postgres'
import type { Payload } from 'payload'
import { z } from 'zod'
import { DAY_MS, ago, list } from './sql'

const ACCEPTING = ['result.accepted', 'ticket.done-elsewhere']

export type ModelCostRow = {
  key: string
  model: string
  provider: string
  connection: string | null
  runs: number
  requests: number
  failed: number
  failedShare: number | null
  cost: number | null
  unpriced: boolean
  unpricedRequests: number
  perAccepted: number | null
  series: number[]
  share: number | null
}

export type ModelCostView = {
  rows: ModelCostRow[]
  total: number
  accepted: number
  perAccepted: number | null
  requests: number
  unpricedRequests: number
  hasUnpriced: boolean
  failedShare: number | null
  top: { model: string; cost: number; share: number } | null
}

export type ModelCostFilter = { workspace: number; product?: number | undefined; days: number; now: Date }

const num = z.coerce.number()
const totalRow = z.object({
  model: z.string(),
  connection: z.string().nullable(),
  connection_name: z.string().nullable(),
  provider: z.string().nullable(),
  runs: num,
  requests: num,
  failed: num,
  cost: num.nullable(),
  unpriced: z.boolean(),
  unpriced_requests: num,
  accepted_tickets: num,
  accepted_all: num,
})
const dayRow = z.object({ model: z.string(), connection: z.string().nullable(), day: z.string(), cost: num.nullable() })

const keyOf = (model: string, connection: string | null): string => `${connection ?? ''}/${model}`

const dayKeys = (now: Date, days: number): string[] =>
  Array.from({ length: days + 1 }, (_, i) => new Date(now.getTime() - (days - i) * DAY_MS).toISOString().slice(0, 10))

type Totals = z.infer<typeof totalRow>
type Daily = z.infer<typeof dayRow>

const queryTotals = async (payload: Payload, filter: ModelCostFilter): Promise<Totals[]> => {
  const { workspace, days, now } = filter
  const since = ago(now, days)
  const productAll = filter.product === undefined ? sql`` : sql`AND q."product_id" = ${filter.product}`
  const found = await payload.db.drizzle.execute(sql`
    SELECT m."model", m."connection", min(c."name") AS connection_name, min(c."provider") AS provider,
      count(DISTINCT m."run_id") AS runs, sum(m."requests") AS requests, sum(m."failed") AS failed,
      sum(m."cost") AS cost, bool_or(m."cost" IS NULL) AS unpriced,
      coalesce(sum(m."requests") FILTER (WHERE m."cost" IS NULL), 0) AS unpriced_requests,
      count(DISTINCT r."id") FILTER (WHERE EXISTS (
        SELECT 1 FROM "events" e WHERE e."record_id" = r."id" AND e."type" IN (${list(ACCEPTING)})
          AND e."created_at" >= ${since}::timestamptz)) AS accepted_tickets,
      (SELECT count(DISTINCT e."record_id") FROM "events" e JOIN "records" q ON q."id" = e."record_id"
        WHERE q."workspace_id" = ${workspace} ${productAll} AND e."type" IN (${list(ACCEPTING)})
          AND e."created_at" >= ${since}::timestamptz) AS accepted_all
    ${scopeOf(filter)}
    GROUP BY m."model", m."connection"`)
  return found.rows.map((row) => totalRow.parse(row))
}

const queryDaily = async (payload: Payload, filter: ModelCostFilter): Promise<Daily[]> => {
  const found = await payload.db.drizzle.execute(sql`
    SELECT m."model", m."connection", m."day", sum(m."cost") AS cost ${scopeOf(filter)}
    GROUP BY m."model", m."connection", m."day"`)
  return found.rows.map((row) => dayRow.parse(row))
}

const scopeOf = (filter: ModelCostFilter) => {
  const product = filter.product === undefined ? sql`` : sql`AND r."product_id" = ${filter.product}`
  return sql`FROM "run_model_cost" m JOIN "stage_runs" s ON s."id" = m."run_id"
    JOIN "records" r ON r."id" = s."record_id"
    LEFT JOIN "connections" c ON c."workspace_id" = m."workspace_id" AND c."slug" = m."connection"
      AND c."kind" = 'llm-provider'
    WHERE r."workspace_id" = ${filter.workspace} ${product} AND m."day" >= ${ago(filter.now, filter.days).slice(0, 10)}`
}

const seriesOf = (daily: Daily[]): Map<string, Map<string, number>> => {
  const series = new Map<string, Map<string, number>>()
  for (const row of daily) {
    const key = keyOf(row.model, row.connection)
    const byDay = series.get(key) ?? new Map<string, number>()
    series.set(key, byDay.set(row.day, row.cost ?? 0))
  }
  return series
}

const rowOf = (row: Totals, total: number, keys: string[], byDay: Map<string, number> | undefined): ModelCostRow => ({
  key: keyOf(row.model, row.connection),
  model: row.model,
  provider: row.provider ?? 'subscription',
  connection: row.connection_name ?? row.connection,
  runs: row.runs,
  requests: Math.round(row.requests),
  failed: Math.round(row.failed),
  failedShare: row.requests === 0 ? null : row.failed / row.requests,
  cost: row.cost,
  unpriced: row.unpriced,
  unpricedRequests: Math.round(row.unpriced_requests),
  perAccepted: row.cost === null || row.accepted_tickets === 0 ? null : row.cost / row.accepted_tickets,
  series: keys.map((day) => byDay?.get(day) ?? 0),
  share: row.cost === null ? null : total === 0 ? 0 : row.cost / total,
})

export const modelCostView = async (payload: Payload, filter: ModelCostFilter): Promise<ModelCostView> => {
  const totals = await queryTotals(payload, filter)
  const series = seriesOf(await queryDaily(payload, filter))
  const accepted = totals[0]?.accepted_all ?? 0
  const total = totals.reduce((sum, row) => sum + (row.cost ?? 0), 0)
  const requests = totals.reduce((sum, row) => sum + row.requests, 0)
  const failed = totals.reduce((sum, row) => sum + row.failed, 0)
  const unpricedRequests = Math.round(totals.reduce((sum, row) => sum + row.unpriced_requests, 0))
  const keys = dayKeys(filter.now, filter.days)
  const rows = totals
    .map((row) => rowOf(row, total, keys, series.get(keyOf(row.model, row.connection))))
    .sort((a, b) => (b.cost ?? -1) - (a.cost ?? -1) || a.key.localeCompare(b.key))
  const first = rows[0]
  return {
    rows,
    total,
    accepted,
    perAccepted: accepted === 0 || total === 0 ? null : total / accepted,
    requests: Math.round(requests),
    unpricedRequests,
    hasUnpriced: unpricedRequests > 0,
    failedShare: requests === 0 ? null : failed / requests,
    top: first?.cost ? { model: first.model, cost: first.cost, share: first.share ?? 0 } : null,
  }
}
