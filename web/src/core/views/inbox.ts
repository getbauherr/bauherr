import { type BoardCard } from './board'

export type InboxCursor = { updatedAt: string; id: number; blocked: boolean }

export type InboxChunk = { cards: BoardCard[]; total: number; cursor: InboxCursor | null }
