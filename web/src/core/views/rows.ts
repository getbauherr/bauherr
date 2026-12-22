import { type Stage } from '../events'
import { type StageEvent } from './card-meta'
import { type StoredCard, type WaitingOn } from '../record/store'

export type ClosedAs =
  | 'answered'
  | 'not-a-bug'
  | 'duplicate'
  | 'not-planned'
  | 'discarded'
  | 'closed-on-forge'
  | 'archived'

export type NoSession = { role: string; since: string }

export type TicketRow = {
  recordId: number
  product: { id: number; name: string }
  repo: string
  number: number
  stage: Stage
  waitingOn: WaitingOn
  rank: number
  card: StoredCard | null
  parked: string | null
  title: string
  enteredAt: string
  verifyRounds: number
  reporterRound: number | null
  questionDrafted: boolean
  ended: 'accepted' | 'closed' | null
  closedAs: ClosedAs | null
  criteria: { met: number; total: number }
  adopted: { pr: number; author: string } | null
  endedAt: string | null
  type: string
  reporter: string
  createdAt: string
  changedAt: string
  planSteps: number
  moves: StageEvent[]
  run: {
    role: 'builder' | 'reviewer' | 'verifier'
    leasedBy: string | null
    step: string | null
    planStep: number | null
    silentMs: number | null
  } | null
  noSession: NoSession | null
}
