import type { Stage } from '../events'
import type { HeldItem } from '../intake/held'
import type { StoredCard, WaitingOn } from '../record/store'
import { type Progress } from './card-meta'
import { type LaneCursor } from './lanes'
import { type CardRelations } from './relations'
import { type ClosedAs, type NoSession } from './rows'
import { type TicketState, type TicketStatus } from './status'

export type BoardCard = {
  recordId: number
  number: number
  repo: string
  title: string
  product: { id: number; name: string }
  stage: Stage
  waitingOn: WaitingOn
  state: TicketState
  status: TicketStatus
  detail: string | null
  enteredAt: string
  run: { role: 'builder' | 'reviewer' | 'verifier'; leasedBy: string | null } | null
  rank: number
  cardKind: StoredCard['card'] | null
  cardReason: string | null
  parkedReason: string | null
  closedAs: ClosedAs | null
  criteria: { met: number; total: number } | null
  adopted: { pr: number; author: string } | null
  noSession: NoSession | null
  progress: Progress | null
  silentMinutes: number | null
  backFrom: { stage: Stage; at: string } | null
  relations: CardRelations | null
}

export type Board = {
  stages: Record<Stage, BoardCard[]>
  held: HeldItem[]
  parked: BoardCard[]
  totals: Record<Stage, number> | null
}

export const laneCursor = (card: BoardCard): LaneCursor => ({
  rank: card.rank,
  enteredAt: card.enteredAt,
  id: card.recordId,
})
