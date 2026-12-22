import { type Finding } from './checks'
import { type HeldUp } from './held-up'
import { type OpenTicket } from './tickets'

export type ReadinessItem = Finding & { ticket: OpenTicket | null }

export type ReadinessView = {
  checkedAt: string | null
  repo: string | null
  items: ReadinessItem[]
  gaps: number
  heldUp: HeldUp
  release: ReleaseState
}

export type ReleaseState = { mode: 'factory' | 'direct'; blocked: boolean; offered: boolean }
