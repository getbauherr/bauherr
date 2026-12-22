import { z } from 'zod'

export const riskSuggestionsSchema = z.array(z.object({ name: z.string(), paths: z.array(z.string()) }))

export type RiskSuggestion = z.infer<typeof riskSuggestionsSchema>[number]
