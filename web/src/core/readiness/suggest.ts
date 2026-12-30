import { z } from 'zod'
export type { RiskSuggestion } from '@/api/generated/RiskSuggestion'

export const riskSuggestionsSchema = z.array(z.object({ name: z.string(), paths: z.array(z.string()) }))
