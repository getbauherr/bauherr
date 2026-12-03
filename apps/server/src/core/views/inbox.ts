import { sql } from '@payloadcms/db-postgres'
import type { Payload } from 'payload'
import { z } from 'zod'
import { toCard, type BoardCard } from './board'
import { loadRows, type RowFilter } from './rows'
import { ago, LIVE_RUN_SQL, LIVE_SQL, noSessionSql, scope, STUCK_SQL, TERMINAL_LIST } from './sql'

export const INBOX_GROUPS = ['you', 'working', 'others', 'done'] as const
export type InboxGroupId = (typeof INBOX_GROUPS)[number]

export type InboxCursor = { updatedAt: string; id: number; blocked: boolean }
export type InboxChunk = { cards: BoardCard[]; total: number; cursor: InboxCursor | null }

const keyRow = z.object({
  id: z.coerce.number(),
  grp: z.enum(INBOX_GROUPS),
  blocked: z.boolean(),
  n: z.coerce.number(),
  at: z.coerce.date(),
})

const group = (now: Date) => sql`CASE
  WHEN NOT ${LIVE_SQL} THEN 'done'
  WHEN r."parked" IS NOT NULL THEN 'others'
  WHEN ${STUCK_SQL} OR r."waiting_on" = 'owner' THEN 'you'
  WHEN r."waiting_on" = 'agents' AND ${noSessionSql(now)} THEN 'you'
  WHEN r."waiting_on" = 'agents' AND s."id" IS NOT NULL THEN 'working'
  ELSE 'others' END`

const blocked = (now: Date) => sql`(${LIVE_SQL} AND r."parked" IS NULL AND NOT ${STUCK_SQL}
  AND r."waiting_on" = 'agents' AND ${noSessionSql(now)})`

const keys = (filter: RowFilter) => sql`SELECT r."id", ${group(filter.now)} AS grp, ${blocked(filter.now)} AS blocked,
    date_trunc('milliseconds', r."updated_at") AS at
  FROM "records" r
  JOIN "products" p ON p."id" = r."product_id"
  LEFT JOIN "stage_runs" s ON ${LIVE_RUN_SQL}
  LEFT JOIN LATERAL (
    SELECT e."created_at" AS at, e."data" ->> 'reason' AS reason FROM "events" e
    WHERE e."record_id" = r."id" AND e."type" IN (${TERMINAL_LIST}) ORDER BY e."id" DESC LIMIT 1
  ) t ON NOT ${LIVE_SQL}
  WHERE ${scope(filter.workspace, filter.product)} AND (${LIVE_SQL} OR (
    r."updated_at" >= ${ago(filter.now, 7)}::timestamptz AND t.reason IS DISTINCT FROM 'archived'
    AND t.at >= ${ago(filter.now, 7)}::timestamptz))`

const cardsOf = async (payload: Payload, filter: RowFilter, ids: number[]): Promise<Map<number, BoardCard>> => {
  if (ids.length === 0) return new Map()
  const rows = await loadRows(payload, { ...filter, ids })
  return new Map(rows.map((row) => [row.recordId, toCard(row)]))
}

const chunkOf = (keys: z.infer<typeof keyRow>[], cards: Map<number, BoardCard>, total: number): InboxChunk => {
  const last = keys.at(-1)
  return {
    cards: keys.flatMap((key) => cards.get(key.id) ?? []),
    total,
    cursor: last ? { updatedAt: last.at.toISOString(), id: last.id, blocked: last.blocked } : null,
  }
}

export const loadInbox = async (
  payload: Payload,
  filter: RowFilter,
  firstSizes: Record<InboxGroupId, number>,
): Promise<Record<InboxGroupId, InboxChunk>> => {
  const result = await payload.db.drizzle.execute(sql`
    SELECT w.* FROM (
      SELECT k.*, row_number() OVER (PARTITION BY grp ORDER BY blocked, at DESC, id DESC) AS rn,
        count(*) OVER (PARTITION BY grp) AS n
      FROM (${keys(filter)}) k) w
    WHERE w.rn <= CASE w.grp
      WHEN 'you' THEN ${firstSizes.you}::int
      WHEN 'working' THEN ${firstSizes.working}::int
      WHEN 'others' THEN ${firstSizes.others}::int
      ELSE ${firstSizes.done}::int END
    ORDER BY w.grp, w.rn`)
  const found = result.rows.map((row) => keyRow.parse(row))
  const cards = await cardsOf(payload, filter, found.map((row) => row.id))
  const chunks = {} as Record<InboxGroupId, InboxChunk>
  for (const group of INBOX_GROUPS) {
    const mine = found.filter((row) => row.grp === group)
    chunks[group] = chunkOf(mine, cards, mine[0]?.n ?? 0)
  }
  return chunks
}

export const inboxMore = async (
  payload: Payload,
  filter: RowFilter,
  input: { group: InboxGroupId; after: InboxCursor; limit: number },
): Promise<InboxChunk> => {
  const result = await payload.db.drizzle.execute(sql`
    SELECT k.*, 0 AS n FROM (${keys(filter)}) k
    WHERE k.grp = ${input.group} AND (k.blocked > ${input.after.blocked} OR (k.blocked = ${input.after.blocked}
      AND (k.at, k.id) < (${input.after.updatedAt}::timestamptz, ${input.after.id})))
    ORDER BY k.blocked, k.at DESC, k.id DESC LIMIT ${input.limit}`)
  const found = result.rows.map((row) => keyRow.parse(row))
  return chunkOf(found, await cardsOf(payload, filter, found.map((row) => row.id)), 0)
}
