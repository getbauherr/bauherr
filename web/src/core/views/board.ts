import type { LaneCursor } from '@/api/types/views'
import type { BoardCard } from '@/api/generated/BoardCard'
export type { Board } from '@/api/generated/Board'

export type { BoardCard }

export const laneCursor = (card: BoardCard): LaneCursor => ({
  rank: card.rank,
  enteredAt: card.enteredAt,
  id: card.recordId,
})
