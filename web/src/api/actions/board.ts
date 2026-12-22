import type { ReactNode } from 'react'
import { itemOf } from '@/components/factory/lane-items'
import type { Item } from '@/components/factory/useOrder'
import type { LaneCursor } from '@/core/views/lanes'
import { blockingFirst } from '@/lib/board-relations'
import type { Show } from '@/lib/factory'
import { api } from '../client'
import type { LaneChunk } from '../types/pages'
import type { LaneQuery, MoveCardRequest } from '../types/requests'
import type { MoveCardResult } from '../types/results'

export async function moveCard(recordId: number, afterId: number | null): Promise<MoveCardResult> {
  const body: MoveCardRequest = { recordId, afterId }
  return api.post('/api/board/move', body)
}

type MoreCards = Omit<LaneQuery, 'product' | 'relation' | 'parent'> & {
  show: Show
  product?: number | undefined
  relation?: LaneQuery['relation'] | undefined
  parent?: LaneQuery['parent'] | undefined
}

export async function moreCards(request: MoreCards): Promise<{ items: Item<ReactNode>[]; cursor: LaneCursor | null }> {
  const { stage, show, cursor, ...query } = request
  const chunk = await api.get<LaneChunk>(`/api/board/lanes/${stage}`, { ...query, cursor: JSON.stringify(cursor) })
  return { items: blockingFirst(chunk.cards).map((card) => itemOf(card, show)), cursor: chunk.cursor }
}
