import { z } from 'zod'
import { suggestionSchema, type Stage } from '../events'
import { type TicketRecord } from './schema'

export const WAITING_ON = ['owner', 'agents', 'reporter', 'author', 'nobody'] as const

export type WaitingOn = (typeof WAITING_ON)[number]

export const cardSchema = z.object({
  card: z.enum(['brief', 'result', 'question']),
  reason: z.string(),
  options: z.array(z.string()),
  text: z.string().optional(),
  suggestion: suggestionSchema.optional(),
  seq: z.number().int().min(0),
})

export type StoredCard = z.infer<typeof cardSchema>

export type StoredRecord = {
  id: number
  workspace: number
  version: number
  stage: Stage
  waitingOn: WaitingOn
  rank: number
  card: StoredCard | null
  parked: string | null
  record: TicketRecord
}
