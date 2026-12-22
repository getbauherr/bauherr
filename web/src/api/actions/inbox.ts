import type { InboxCursor } from '@/core/views/inbox'
import { INBOX_PAGE, rowOf, type InboxRow } from '@/lib/inbox-entries'
import { api } from '../client'
import type { InboxMore } from '../types/pages'
import type { TextRequest } from '../types/requests'
import type { SteerResult } from '../types/results'

export type { SteerResult }

export async function moreInbox(
  cursor: InboxCursor,
  limit = INBOX_PAGE,
): Promise<{ rows: InboxRow[]; cursor: InboxCursor | null }> {
  const more = await api.get<InboxMore>('/api/inbox/more', { limit, cursor: JSON.stringify(cursor) })
  return { rows: more.cards.map(rowOf), cursor: more.cursor }
}

export async function steerTicket({ recordId, text }: TextRequest & { recordId: number }): Promise<SteerResult> {
  return api.post(`/api/tickets/${recordId}/steer`, { text })
}

export async function noteUndone(recordId: number): Promise<void> {
  await api.post(`/api/tickets/${recordId}/steer/undone`)
}
