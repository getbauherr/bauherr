'use server'
import { notFound } from 'next/navigation'
import { z } from 'zod'
import { inboxMore, type InboxCursor } from '../../../../core/views/inbox'
import { MAX_WINDOW } from '../../lib/chunks'
import { INBOX_PAGE, rowOf, type InboxRow } from '../../lib/inbox-entries'
import { currentWorkspace, payloadClient } from '../../lib/session'

const input = z.object({
  limit: z.number().int().min(1).max(MAX_WINDOW),
  cursor: z.object({ updatedAt: z.iso.datetime(), id: z.number().int().positive(), blocked: z.boolean() }),
})

export async function moreInbox(
  cursor: InboxCursor,
  limit = INBOX_PAGE,
): Promise<{ rows: InboxRow[]; cursor: InboxCursor | null }> {
  const { workspace } = await currentWorkspace()
  const parsed = input.safeParse({ cursor, limit })
  if (!workspace || !parsed.success) return notFound()
  const chunk = await inboxMore(await payloadClient(), { workspace: workspace.id, now: new Date() }, {
    group: 'you',
    after: parsed.data.cursor,
    limit: parsed.data.limit,
  })
  const rows = chunk.cards.map(rowOf)
  return { rows, cursor: rows.length === parsed.data.limit ? chunk.cursor : null }
}
