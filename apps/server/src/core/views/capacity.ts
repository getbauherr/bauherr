import { sql } from '@payloadcms/db-postgres'
import type { Payload } from 'payload'
import { z } from 'zod'
import { IDLE_WINDOW_MS } from './sessions'

export type Capacity = { builders: number; reviewers: number; slots: number; busy: number }

const row = z.object({
  builders: z.coerce.number(),
  reviewers: z.coerce.number(),
  slots: z.coerce.number(),
  busy: z.coerce.number(),
})

export const capacityOf = async (payload: Payload, workspace: number, now: Date): Promise<Capacity> => {
  const at = now.toISOString()
  const recently = new Date(now.getTime() - IDLE_WINDOW_MS).toISOString()
  const result = await payload.db.drizzle.execute(sql`
    SELECT count(*) FILTER (WHERE a."role" = 'builder') AS builders,
      count(*) FILTER (WHERE a."role" = 'reviewer') AS reviewers,
      coalesce(sum(a."capacity"), 0) AS slots,
      coalesce(sum(live.busy), 0) AS busy
    FROM "agent_sessions" a
    LEFT JOIN LATERAL (
      SELECT count(*) AS busy FROM "stage_runs" s
      WHERE s."workspace_id" = a."workspace_id" AND s."leased_by" = a."public_id" AND s."status" = 'claimed'
        AND s."lease_expires_at" > ${at}::timestamptz) live ON true
    WHERE a."workspace_id" = ${workspace} AND a."disconnected_at" IS NULL
      AND a."last_seen_at" >= ${recently}::timestamptz`)
  return row.parse(result.rows[0])
}
