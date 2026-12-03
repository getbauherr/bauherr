import { sql } from '@payloadcms/db-postgres'
import type { Payload } from 'payload'
import { z } from 'zod'
import { stageSchema, type Stage } from '../events'
import { MOVE_TYPES, type StageEvent } from './card-meta'
import { cardSchema, WAITING_ON, type StoredCard, type WaitingOn } from '../record/store'
import {
  ago,
  ENTRY_TABLE,
  LIVE_RUN_SQL,
  LIVE_SQL,
  list,
  noSessionSql,
  planStepSql,
  scope,
  silentSql,
  TERMINAL_LIST,
} from './sql'

export type RowFilter = {
  workspace: number
  product?: number
  now: Date
  history?: 'week' | 'all'
  ids?: number[]
  without?: number[]
}

export type Fragment = ReturnType<typeof sql>

const count = z.coerce.number()

const rowSchema = z.object({
  id: count,
  product_id: count,
  product_name: z.string(),
  source_repo: z.string(),
  source_number: count,
  stage: stageSchema,
  waiting_on: z.enum(WAITING_ON),
  rank: count,
  card: cardSchema.nullable(),
  parked: z.string().nullable(),
  title: z.string().nullable(),
  entered_at: z.coerce.date(),
  verify_rounds: count,
  reporter_round: count.nullable(),
  question_drafted: z.boolean(),
  terminal_type: z.string().nullable(),
  terminal_at: z.coerce.date().nullable(),
  role: z.enum(['builder', 'reviewer', 'verifier']).nullable(),
  leased_by: z.string().nullable(),
  run_queued_at: z.coerce.date().nullable(),
  no_session: z.boolean(),
  step: z.string().nullable(),
  plan_step: count.nullable(),
  silent_ms: count.nullable(),
  plan_steps: count,
  moves: z.array(z.object({ type: z.string(), at: z.coerce.date() })).nullable(),
  terminal_reason: z.string().nullable(),
  criteria_total: count,
  criteria_met: count,
  adopted_pr: count.nullable(),
  adopted_by: z.string().nullable(),
  type: z.string(),
  reporter: z.string(),
  created_at: z.coerce.date(),
  changed_at: z.coerce.date(),
})

export type ClosedAs =
  | 'answered'
  | 'not-a-bug'
  | 'duplicate'
  | 'not-planned'
  | 'discarded'
  | 'closed-on-forge'
  | 'archived'

export type NoSession = { role: string; since: string }

export type TicketRow = {
  recordId: number
  product: { id: number; name: string }
  repo: string
  number: number
  stage: Stage
  waitingOn: WaitingOn
  rank: number
  card: StoredCard | null
  parked: string | null
  title: string
  enteredAt: Date
  verifyRounds: number
  reporterRound: number | null
  questionDrafted: boolean
  ended: 'accepted' | 'closed' | null
  closedAs: ClosedAs | null
  criteria: { met: number; total: number }
  adopted: { pr: number; author: string } | null
  endedAt: Date | null
  type: string
  reporter: string
  createdAt: Date
  changedAt: Date
  planSteps: number
  moves: StageEvent[]
  run: {
    role: 'builder' | 'reviewer' | 'verifier'
    leasedBy: string | null
    step: string | null
    planStep: number | null
    silentMs: number | null
  } | null
  noSession: NoSession | null
}

const ACCEPTED = ['result.accepted', 'production.approved', 'ticket.done-elsewhere']

const CLOSED_AS: ClosedAs[] = [
  'answered',
  'not-a-bug',
  'duplicate',
  'not-planned',
  'discarded',
  'closed-on-forge',
  'archived',
]

export const closedAsOf = (type: string | null, reason: string | null): ClosedAs | null => {
  if (type === 'brief.discarded') return 'discarded'
  return CLOSED_AS.find((known) => known === reason) ?? null
}

export const endedOf = (type: string | null): 'accepted' | 'closed' | null =>
  type === null ? null : ACCEPTED.includes(type) ? 'accepted' : 'closed'

const adoptedOf = (r: z.infer<typeof rowSchema>): TicketRow['adopted'] =>
  r.adopted_pr === null ? null : { pr: r.adopted_pr, author: r.adopted_by ?? '' }

const noSessionOf = (r: z.infer<typeof rowSchema>): NoSession | null =>
  r.role !== null && r.run_queued_at !== null && r.no_session
    ? { role: r.role, since: r.run_queued_at.toISOString() }
    : null

const toRow = (raw: unknown): TicketRow => {
  const r = rowSchema.parse(raw)
  const ended = endedOf(r.terminal_type)
  const live = r.waiting_on !== 'nobody' || r.parked !== null
  return {
    recordId: r.id,
    product: { id: r.product_id, name: r.product_name },
    repo: r.source_repo,
    number: r.source_number,
    stage: live ? r.stage : 'done',
    waitingOn: r.waiting_on,
    rank: r.rank,
    card: r.card,
    parked: r.parked,
    title: r.title ?? `#${r.source_number}`,
    enteredAt: r.entered_at,
    verifyRounds: r.verify_rounds,
    reporterRound: r.reporter_round,
    questionDrafted: r.question_drafted,
    ended: live ? null : (ended ?? 'closed'),
    endedAt: r.terminal_at,
    closedAs: !live && ended === 'closed' ? closedAsOf(r.terminal_type, r.terminal_reason) : null,
    criteria: { met: r.criteria_met, total: r.criteria_total },
    adopted: adoptedOf(r),
    type: r.type,
    reporter: r.reporter,
    createdAt: r.created_at,
    changedAt: r.changed_at,
    planSteps: r.plan_steps,
    moves: r.moves ?? [],
    run:
      r.role === null
        ? null
        : { role: r.role, leasedBy: r.leased_by, step: r.step, planStep: r.plan_step, silentMs: r.silent_ms },
    noSession: noSessionOf(r),
  }
}

const idList = (ids: number[]) => sql.join(ids.map((id) => sql`${id}`), sql`, `)

const onlyIds = (ids: number[] | undefined) => {
  if (ids === undefined) return sql``
  return ids.length === 0 ? sql`AND false` : sql`AND r."id" IN (${idList(ids)})`
}

export const rowsSql = (filter: RowFilter) => {
  const everything = filter.history === 'all' ? sql`true` : sql`false`
  const only = onlyIds(filter.ids)
  const except = filter.without?.length ? sql`AND r."id" NOT IN (${idList(filter.without)})` : sql``
  return sql`
    SELECT r."id", r."product_id", p."name" AS product_name, r."source_repo", r."source_number", r."stage",
      r."waiting_on", r."rank", r."card", r."parked", i."title",
      date_trunc('milliseconds', ev."entered_at") AS entered_at, ev."verify_rounds",
      ev."reporter_round", ev."question_drafted", ev."terminal_type", ev."terminal_at", s."role", s."leased_by",
      ev."moves", s."created_at" AS run_queued_at, ${noSessionSql(filter.now)} AS no_session,
      s."steps" -> -1 ->> 'text' AS step, ${planStepSql} AS plan_step, ${silentSql(filter.now)} AS silent_ms,
      jsonb_array_length(coalesce(r."data" -> 'plan' -> 'steps', '[]'::jsonb)) AS plan_steps, ev."terminal_reason",
      jsonb_array_length(coalesce(r."data" -> 'criteria', '[]'::jsonb)) AS criteria_total,
      (SELECT count(*) FROM jsonb_array_elements(coalesce(r."data" -> 'criteria', '[]'::jsonb)) c
        WHERE c ->> 'status' = 'met') AS criteria_met,
      (r."data"->'source'->'adopted'->>'pr')::integer AS adopted_pr,
      r."data"->>'type' AS type, r."data"->'source'->>'reporter' AS reporter, r."created_at",
      date_trunc('milliseconds', greatest(r."created_at", ev."changed_at")) AS changed_at,
      (SELECT a."author" FROM "mirror_items" a WHERE a."workspace_id" = r."workspace_id"
        AND a."repo" = r."source_repo" AND a."kind" = 'pr'
        AND a."number" = (r."data"->'source'->'adopted'->>'pr')::integer) AS adopted_by
    FROM "records" r
    JOIN "products" p ON p."id" = r."product_id"
    LEFT JOIN "mirror_items" i ON i."workspace_id" = r."workspace_id" AND i."repo" = r."source_repo"
      AND i."number" = r."source_number"
    LEFT JOIN "stage_runs" s ON ${LIVE_RUN_SQL}
    LEFT JOIN LATERAL (
      SELECT coalesce(max(e."created_at") FILTER (
          WHERE m."stage" = CASE WHEN ${LIVE_SQL} THEN r."stage" ELSE 'done' END), r."created_at") AS entered_at,
        count(*) FILTER (WHERE e."type" = 'verify.changes') AS verify_rounds,
        max((e."data"->>'round')::integer) FILTER (WHERE e."type" = 'intake.asked') AS reporter_round,
        NOT coalesce(max(e."id") FILTER (WHERE e."type" = 'forge.write.done' AND e."data"->>'kind' = 'question')
          > max(e."id") FILTER (WHERE e."type" = 'intake.asked'), false) AS question_drafted,
        (array_agg(e."type" ORDER BY e."id" DESC) FILTER (WHERE e."type" IN (${TERMINAL_LIST})))[1] AS terminal_type,
        (array_agg(e."data" ->> 'reason' ORDER BY e."id" DESC) FILTER (WHERE e."type" IN (${TERMINAL_LIST})))[1]
          AS terminal_reason,
        max(e."created_at") FILTER (WHERE e."type" IN (${TERMINAL_LIST})) AS terminal_at,
        max(e."created_at") AS changed_at,
        jsonb_agg(jsonb_build_object('type', e."type", 'at', e."created_at") ORDER BY e."id")
          FILTER (WHERE e."type" IN (${list(MOVE_TYPES)})) AS moves
      FROM "events" e LEFT JOIN ${ENTRY_TABLE} ON m."type" = e."type" WHERE e."record_id" = r."id"
    ) ev ON true
    WHERE ${scope(filter.workspace, filter.product)} ${only} ${except}
      AND (${LIVE_SQL} OR ${everything} OR (r."updated_at" >= ${ago(filter.now, 7)}::timestamptz
        AND ev."terminal_reason" IS DISTINCT FROM 'archived'))`
}

export const ROW_ORDER = sql`"rank", "entered_at", "id"`

export const queryRows = async (payload: Payload, statement: Fragment): Promise<TicketRow[]> =>
  (await payload.db.drizzle.execute(statement)).rows.map(toRow)

export const loadRows = (payload: Payload, filter: RowFilter): Promise<TicketRow[]> =>
  queryRows(payload, sql`SELECT q.* FROM (${rowsSql(filter)}) q ORDER BY ${ROW_ORDER}`)
