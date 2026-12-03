import { sql } from '@payloadcms/db-postgres'
import { z } from 'zod'
import type { Criterion, Decision, TicketRecord } from '../../src/core/record/schema'
import { readRecord } from '../../src/core/record/store'
import type { Engine } from './harness'
import { pooled } from './pool'
import { edit, mirrorSource, toBrief } from './scenario'

export const GRILL_QUESTION = 'Where should the export file live while it is built?'

const criterion = (n: number, text: string): Criterion => ({
  id: `c${n}`,
  text,
  verify: { kind: 'test', how: 'Run the export test' },
  status: 'open',
  proof: [],
})

const WHERE: Decision = {
  id: 'd1',
  question: GRILL_QUESTION,
  options: [
    { id: 'disk', label: 'Disk', preview: 'Write the file to local disk first: simple, but the disk can fill up.' },
    { id: 'bucket', label: 'Object storage', preview: 'Stream it to a bucket: it scales, needs a Connection.' },
  ],
  recommended: 'bucket',
  part: 'step1',
  why: 'Plan step 1 streams the file, and where it is written decides what happens when the disk is full.',
}

export const grillFields: Partial<TicketRecord> = {
  goal: 'Exports over 50 MB finish instead of timing out.',
  criteria: [
    criterion(1, 'An export between 50 MB and 500 MB finishes and can be downloaded.'),
    criterion(2, 'The export page shows a progress bar while the export runs.'),
    criterion(3, 'Exports under 50 MB behave as before.'),
  ],
  outOfScope: ['New export formats.'],
  risk: { door: 'two-way', areas: ['export'], rollback: 'Revert the pull request.' },
  decisions: [WHERE],
  plan: { steps: ['Stream the export to a temporary file.', 'Add a CSV writer.', 'Show progress on the export page.'] },
}

export const MOCKUP_PAGE = [
  '<!doctype html><html><body style="margin:0;font:14px system-ui;background:#f8fafc;color:#0f172a">',
  '<div style="padding:22px 28px"><h1 style="font-size:18px;margin:0 0 4px">Export</h1>',
  '<p style="margin:0 0 16px;color:#64748b">Orders 2024, 212 MB</p>',
  '<div style="height:12px;background:#e2e8f0;border-radius:6px">',
  '<div style="width:62%;height:100%;background:#4f46e5">',
  '</div></div><p style="margin:8px 0 14px;color:#64748b">Exporting, about 3 minutes left</p>',
  '</div></body></html>',
].join('')

export const MOCKUP_CAPTION = 'Export page, progress while a large export runs'

const idOf = z.object({ id: z.coerce.number() })

export const addHtmlMockup = async (e: Engine, recordId: number): Promise<void> => {
  const found = await e.db.payload.db.drizzle.execute(sql`
    SELECT "id" FROM "stage_runs"
    WHERE "record_id" = ${recordId} AND "stage" = 'brief' ORDER BY "id" DESC LIMIT 1`)
  const run = idOf.parse(found.rows[0]).id
  await e.db.payload.db.drizzle.execute(sql`
    INSERT INTO "attachments" ("workspace_id", "record_id", "run_id", "stage", "kind", "caption", "content_type",
      "byte_size", "content", "token_hash", "lease_hash", "expires_at", "updated_at", "created_at")
    VALUES (${e.db.workspace}, ${recordId}, ${run}, 'brief', 'mockup', ${MOCKUP_CAPTION}, 'text/html',
      ${MOCKUP_PAGE.length}, ${Buffer.from(MOCKUP_PAGE).toString('base64')}, ${`seed-html-${recordId}`}, 'seed', now(),
      now(), now())`)
}

export const GRILL_TITLES = {
  briefGrill: 'Brief refined with the factory',
  briefGrillFail: 'Brief whose refinement fails',
  briefGrillAsk: 'Brief with a question for the factory',
  briefGrillDown: 'Brief without a connected model',
  briefGrillPin: 'Brief with a page to pin comments on',
  briefDiscard: 'Brief to discard unanswered',
} as const

export const seedGrillTickets = async (e: Engine): Promise<void> => {
  const mirror = await mirrorSource(e)
  const open = async (title: string, html: boolean) => {
    const id = await toBrief(e, true)
    await edit(e, id, 'brief', grillFields)
    if (html) await addHtmlMockup(e, id)
    const { source } = (await readRecord(e.db.payload, id)).record
    await mirror.item(source.number, { title })
    return id
  }
  for (const [name, title] of Object.entries(GRILL_TITLES)) {
    await pooled((n) => open(`${title} ${n}`, name === 'briefGrillPin'))
  }
}
