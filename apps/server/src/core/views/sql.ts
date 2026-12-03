import { sql } from '@payloadcms/db-postgres'
import type { EventType, Stage } from '../events'
import { STUCK_REASONS } from './status'

export const STAGE_ENTRY: Partial<Record<EventType, Stage>> = {
  'intake.accepted': 'brief',
  'brief.approved': 'build',
  'build.submitted': 'verify',
  'verify.passed': 'ship',
  'verify.overridden': 'ship',
  'verify.changes': 'build',
  'result.sent-back': 'build',
  'result.accepted': 'done',
  'production.approved': 'done',
  'ticket.closed': 'done',
  'ticket.done-elsewhere': 'done',
  'intake.closed': 'done',
  'brief.discarded': 'done',
}

export const TERMINAL_EVENTS: EventType[] = [
  'result.accepted',
  'production.approved',
  'ticket.closed',
  'ticket.done-elsewhere',
  'intake.closed',
  'brief.discarded',
]

export const DAY_MS = 86_400_000

export const AGENT_SILENCE_MS = 10 * 60_000

export const list = (values: readonly string[]) => sql.join(values.map((value) => sql`${value}`), sql`, `)

export const ENTRY_TABLE = sql`(VALUES ${sql.join(
  Object.entries(STAGE_ENTRY).map(([type, stage]) => sql`(${type}::text, ${stage}::text)`),
  sql`, `,
)}) AS m("type", "stage")`

export const TERMINAL_LIST = list(TERMINAL_EVENTS)
export const STUCK_SQL = sql`coalesce(r."card"->>'card' = 'question'
  AND r."card"->>'reason' IN (${list(STUCK_REASONS)}), false)`
export const LIVE_SQL = sql`(r."waiting_on" <> 'nobody' OR r."parked" IS NOT NULL)`
export const LIVE_RUN_SQL = sql`s."record_id" = r."id" AND s."status" IN ('queued', 'claimed')`

export const scope = (workspace: number, product: number | undefined) =>
  sql`r."workspace_id" = ${workspace} ${product === undefined ? sql`` : sql`AND r."product_id" = ${product}`}`

export const ago = (now: Date, days: number): string => new Date(now.getTime() - days * DAY_MS).toISOString()

export const noSessionSql = (now: Date) => {
  const since = new Date(now.getTime() - AGENT_SILENCE_MS).toISOString()
  return sql`coalesce(s."status" = 'queued' AND coalesce(p."executor", 'session') = 'session'
    AND NOT EXISTS (SELECT 1 FROM "agent_sessions" a WHERE a."workspace_id" = s."workspace_id"
      AND a."role" = s."role" AND a."disconnected_at" IS NULL AND a."last_seen_at" >= ${since}::timestamptz), false)`
}

export const planStepSql = sql`(SELECT (x."e" ->> 'planStep')::integer
  FROM jsonb_array_elements(s."steps") WITH ORDINALITY AS x("e", "n")
  WHERE x."e" -> 'planStep' IS NOT NULL ORDER BY x."n" DESC LIMIT 1)`

export const silentSql = (now: Date) => {
  const at = now.toISOString()
  return sql`CASE WHEN s."status" = 'claimed'
    THEN (extract(epoch FROM ${at}::timestamptz - s."updated_at") * 1000)::bigint END`
}
