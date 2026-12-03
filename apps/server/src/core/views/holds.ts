import { sql } from '@payloadcms/db-postgres'
import type { Payload } from 'payload'
import { z } from 'zod'
import { stageSchema, type Stage } from '../events'
import { loadNotStarted } from '../readiness/not-started'
import { loadRows } from './rows'
import { AGENT_SILENCE_MS } from './sql'
import { isStuck } from './status'

export type Hold =
  | { kind: 'product-observing'; product: number; name: string; waiting: number }
  | { kind: 'no-agent-connected'; role: string; queued: number; byStage: { stage: Stage; queued: number }[] }
  | { kind: 'runner-idle'; queued: number }
  | { kind: 'tickets-stuck'; tickets: { recordId: number; repo: string; number: number }[] }
  | { kind: 'sync-failed'; repo: string; error: string; at: string | null }
  | { kind: 'checks-not-started'; recordId: number; number: number; waitedMinutes: number }

export type NoAgentHold = Extract<Hold, { kind: 'no-agent-connected' }>

export type HoldFilter = { workspace: number; now: Date }

const count = z.coerce.number()
const observingRow = z.object({ id: count, name: z.string(), waiting: count })
const queuedRow = z.object({
  stage: stageSchema,
  role: z.string(),
  executor: z.string(),
  queued: count,
  stale: count,
  silent: z.boolean(),
})
const failedRow = z.object({ repo: z.string(), error: z.string(), at: z.coerce.date().nullable() })

const observing = async (payload: Payload, { workspace }: HoldFilter): Promise<Hold[]> => {
  const result = await payload.db.drizzle.execute(sql`
    SELECT p."id", p."name", count(r."id") AS waiting FROM "products" p
    JOIN "records" r ON r."product_id" = p."id" AND r."workspace_id" = p."workspace_id"
      AND (r."waiting_on" <> 'nobody' OR r."parked" IS NOT NULL)
    WHERE p."workspace_id" = ${workspace} AND p."state" = 'observing'
    GROUP BY p."id", p."name" ORDER BY p."id"`)
  return result.rows.map((row) => {
    const parsed = observingRow.parse(row)
    return { kind: 'product-observing', product: parsed.id, name: parsed.name, waiting: parsed.waiting }
  })
}

const queuedRows = async (payload: Payload, { workspace, now }: HoldFilter) => {
  const since = new Date(now.getTime() - AGENT_SILENCE_MS).toISOString()
  const result = await payload.db.drizzle.execute(sql`
    SELECT s."stage", s."role", coalesce(p."executor", 'session') AS executor, count(*) AS queued,
      count(*) FILTER (WHERE s."created_at" < ${since}::timestamptz) AS stale,
      NOT EXISTS (
        SELECT 1 FROM "agent_sessions" a WHERE a."workspace_id" = s."workspace_id" AND a."role" = s."role"
          AND a."disconnected_at" IS NULL AND a."last_seen_at" >= ${since}::timestamptz) AS silent
    FROM "stage_runs" s JOIN "records" r ON r."id" = s."record_id" JOIN "products" p ON p."id" = r."product_id"
    WHERE s."workspace_id" = ${workspace} AND s."status" = 'queued'
    GROUP BY s."stage", s."role", s."workspace_id", 3 ORDER BY s."role", s."stage"`)
  return result.rows.map((row) => queuedRow.parse(row))
}

type Queued = Awaited<ReturnType<typeof queuedRows>>

const sessionHolds = (rows: Queued): NoAgentHold[] => {
  const silent = rows.filter((row) => row.executor === 'session' && row.silent)
  return [...new Set(silent.map((row) => row.role))].map((role): NoAgentHold => {
    const byStage = silent.filter((row) => row.role === role).map((row) => ({ stage: row.stage, queued: row.queued }))
    return { kind: 'no-agent-connected', role, queued: byStage.reduce((sum, row) => sum + row.queued, 0), byStage }
  })
}

const runnerHolds = (rows: Queued): Hold[] => {
  const stale = rows.filter((row) => row.executor === 'runner').reduce((sum, row) => sum + row.stale, 0)
  return stale > 0 ? [{ kind: 'runner-idle', queued: stale }] : []
}

export const noAgentConnected = async (payload: Payload, filter: HoldFilter): Promise<NoAgentHold[]> =>
  sessionHolds(await queuedRows(payload, filter))

const unattended = async (payload: Payload, filter: HoldFilter): Promise<Hold[]> => {
  const rows = await queuedRows(payload, filter)
  return [...sessionHolds(rows), ...runnerHolds(rows)]
}

const stuck = async (payload: Payload, filter: HoldFilter): Promise<Hold[]> => {
  const tickets = (await loadRows(payload, filter))
    .filter((row) => row.parked === null && isStuck(row.card))
    .map((row) => ({ recordId: row.recordId, repo: row.repo, number: row.number }))
  return tickets.length ? [{ kind: 'tickets-stuck', tickets }] : []
}

const failedSyncs = async (payload: Payload, { workspace }: HoldFilter): Promise<Hold[]> => {
  const result = await payload.db.drizzle.execute(sql`
    SELECT "repo", "last_error" AS error, "last_polled_at" AS at FROM "ticket_sources"
    WHERE "workspace_id" = ${workspace} AND "last_error" IS NOT NULL ORDER BY "id"`)
  return result.rows.map((row) => {
    const parsed = failedRow.parse(row)
    return { kind: 'sync-failed', repo: parsed.repo, error: parsed.error, at: parsed.at?.toISOString() ?? null }
  })
}

const checksNotStarted = async (payload: Payload, { workspace, now }: HoldFilter): Promise<Hold[]> =>
  (await loadNotStarted(payload, { workspace, now })).map(
    ({ recordId, number, waitedMinutes }): Hold => ({ kind: 'checks-not-started', recordId, number, waitedMinutes }),
  )

export const holds = async (payload: Payload, filter: HoldFilter): Promise<Hold[]> => [
  ...(await observing(payload, filter)),
  ...(await unattended(payload, filter)),
  ...(await stuck(payload, filter)),
  ...(await failedSyncs(payload, filter)),
  ...(await checksNotStarted(payload, filter)),
]
