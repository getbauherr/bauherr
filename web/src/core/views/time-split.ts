import type { Stage } from '../events'

export const PARTS = ['agent', 'you', 'ci', 'queued'] as const

export type Part = (typeof PARTS)[number]

export type Split = Record<Part, number>

export type Stay = { stage: Exclude<Stage, 'done'>; seconds: number; split: Split }

export type TicketTime = {
  createdAt: string
  doneAt: string | null
  closed: boolean
  seconds: number
  stays: Stay[]
  you: number
  verifyRounds: number
  sentBack: number
  briefsChanged: number
}
