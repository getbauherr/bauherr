import { sql } from '@payloadcms/db-postgres'
import type { Payload } from 'payload'
import { z } from 'zod'
import { LIVE_RUN_SQL, noSessionSql, scope, STUCK_SQL } from './sql'

export const waitingOnOwner = async (payload: Payload, workspace: number): Promise<number> => {
  const result = await payload.db.drizzle.execute(sql`
    SELECT count(*) AS n FROM "records" r
    JOIN "products" p ON p."id" = r."product_id"
    LEFT JOIN "stage_runs" s ON ${LIVE_RUN_SQL}
    WHERE ${scope(workspace, undefined)} AND r."parked" IS NULL AND r."waiting_on" <> 'nobody'
      AND (r."waiting_on" = 'owner' OR ${STUCK_SQL}
        OR (r."waiting_on" = 'agents' AND ${noSessionSql(new Date())}))`)
  return z.object({ n: z.coerce.number() }).parse(result.rows[0]).n
}
