import { createHash, randomBytes } from 'node:crypto'
import { sql } from '@payloadcms/db-postgres'
import { z } from 'zod'
import { HTML_TYPE } from '../attachments/image'
import type { Conn } from '../conn'

const row = z.object({
  id: z.coerce.number(),
  run_id: z.coerce.number(),
  workspace_id: z.coerce.number(),
  caption: z.string(),
  content: z.string(),
})

export type HtmlMockup = { id: number; runId: number; workspace: number; caption: string; html: string }

export const latestHtmlMockup = async (db: Conn, recordId: number): Promise<HtmlMockup | null> => {
  const found = await db.db.drizzle.execute(sql`
    SELECT a."id", a."run_id", a."workspace_id", a."caption", a."content" FROM "attachments" a
    WHERE a."record_id" = ${recordId} AND a."kind" = 'mockup' AND a."content_type" = ${HTML_TYPE}
      AND a."content" IS NOT NULL AND a."run_id" = (
        SELECT s."id" FROM "stage_runs" s
        WHERE s."record_id" = ${recordId} AND s."stage" = 'brief' AND s."status" = 'submitted'
        ORDER BY s."id" DESC LIMIT 1)
    ORDER BY a."id" DESC LIMIT 1`)
  if (!found.rows[0]) return null
  const parsed = row.parse(found.rows[0])
  return {
    id: parsed.id,
    runId: parsed.run_id,
    workspace: parsed.workspace_id,
    caption: parsed.caption,
    html: Buffer.from(parsed.content, 'base64').toString('utf8'),
  }
}

export const addMockupVersion = async (
  db: Conn,
  recordId: number,
  previous: HtmlMockup,
  html: string,
): Promise<number> => {
  const bytes = Buffer.from(html, 'utf8')
  const sha = createHash('sha256').update(bytes).digest('hex')
  const inserted = await db.db.drizzle.execute(sql`
    INSERT INTO "attachments" ("workspace_id", "record_id", "run_id", "stage", "kind", "caption", "content_type",
      "byte_size", "sha256", "content", "token_hash", "lease_hash", "expires_at", "updated_at", "created_at")
    VALUES (${previous.workspace}, ${recordId}, ${previous.runId}, 'brief', 'mockup', ${previous.caption}, ${HTML_TYPE},
      ${bytes.length}, ${sha}, ${bytes.toString('base64')}, ${randomBytes(32).toString('hex')}, 'refine', now(),
      now(), now())
    RETURNING "id"`)
  return z.coerce.number().parse(inserted.rows[0]?.id)
}
