import type { BoardCard } from '../../../core/views/board'
import type { InboxChunk, InboxCursor } from '../../../core/views/inbox'
import { noSessionSentence } from './no-session'

export const INBOX_PAGE = 50

export const WAITS = ['Brief', 'Result', 'Question', 'Failed', 'Session'] as const
export type Waits = (typeof WAITS)[number]

export type InboxRow = {
  id: string
  number: number
  title: string
  product: string
  waits: Waits
  sentence: string | null
  role: string | null
  since: string
  href: string
}

export const ticketPath = (recordId: number): string => `/tickets/${recordId}`

export const waitsOf = (card: Pick<BoardCard, 'cardKind' | 'cardReason' | 'noSession'>): Waits => {
  if (card.noSession) return 'Session'
  if (card.cardKind === 'brief') return 'Brief'
  if (card.cardKind === 'result') return 'Result'
  return card.cardReason === 'failed-runs' ? 'Failed' : 'Question'
}

export const rowOf = (card: BoardCard): InboxRow => ({
  id: String(card.recordId),
  number: card.number,
  title: card.title,
  product: card.product.name,
  waits: waitsOf(card),
  sentence: card.noSession ? noSessionSentence(card.number, card.noSession) : null,
  role: card.noSession?.role ?? null,
  since: card.enteredAt,
  href: ticketPath(card.recordId),
})

export const neighbour = (rows: InboxRow[], current: string | null, step: 1 | -1): string | null => {
  if (rows.length === 0) return null
  const at = current === null ? -1 : rows.findIndex((row) => row.id === current)
  return rows[Math.min(rows.length - 1, Math.max(0, at + step))]?.id ?? null
}

export const mergeRows = (base: InboxRow[], extra: InboxRow[]): InboxRow[] => {
  const known = new Set(base.map((row) => row.id))
  return [...base, ...extra.filter((row) => !known.has(row.id))]
}

export type Paging = { cursor: InboxCursor | null; total: number; shown: number }

export const pagingOf = (chunk: InboxChunk): Paging => ({
  cursor: chunk.cards.length >= INBOX_PAGE ? chunk.cursor : null,
  total: chunk.total,
  shown: chunk.cards.length,
})
