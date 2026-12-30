import type { RecordType } from '../record/schema'
export type { FactsSimilar } from '@/api/generated/FactsSimilar'
export type { FactsRound } from '@/api/generated/FactsRound'
export type { IntakeFacts } from '@/api/generated/IntakeFacts'

export const REQUIRED_FIELDS: Record<RecordType, string[]> = {
  bug: ['what happened', 'what was expected', 'steps to reproduce', 'where'],
  change: ['who needs it', 'what', 'why'],
  question: [],
  chore: [],
}
