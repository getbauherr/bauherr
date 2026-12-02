'use client'
import { moreInbox } from '../../(shell)/inbox/actions'
import { INBOX_PAGE, type InboxRow, type Paging } from '../../lib/inbox-entries'
import { useChunks } from '../useChunks'

export type More = { left: number; loading: boolean; load: () => void }

const fetchAfter = async (after: NonNullable<Paging['cursor']>, limit: number) => {
  const chunk = await moreInbox(after, limit)
  return { items: chunk.rows, cursor: chunk.cursor }
}

export function usePagedRows(paging: Paging): { extras: InboxRow[]; more: More } {
  const chunks = useChunks<InboxRow, NonNullable<Paging['cursor']>>(paging.cursor, INBOX_PAGE, fetchAfter)
  const left = chunks.cursor === null ? 0 : paging.total - paging.shown - chunks.items.length
  return { extras: chunks.items, more: { left: Math.max(0, left), loading: chunks.loading, load: chunks.load } }
}
