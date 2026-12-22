import type { DroppedCriterion } from '../record/schema'

export type DecisionView = {
  ask: string
  options: string[]
  recommended: string | null
  suggestedCriteria: string[] | null
  criteria: { id: string; text: string }[]
  dropped: DroppedCriterion[]
}
