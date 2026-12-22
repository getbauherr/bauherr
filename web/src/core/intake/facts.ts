import type { RecordType } from '../record/schema'

export const REQUIRED_FIELDS: Record<RecordType, string[]> = {
  bug: ['what happened', 'what was expected', 'steps to reproduce', 'where'],
  change: ['who needs it', 'what', 'why'],
  question: [],
  chore: [],
}

export type FactsSimilar = { number: number; title: string; state: string }

export type FactsRound = { round: number; questions: string; replies: string[] }

export type IntakeFacts = { missing: string[]; similar: FactsSimilar[]; rounds: FactsRound[] }
