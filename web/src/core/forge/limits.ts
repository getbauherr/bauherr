import { z } from 'zod'

const limitsSchema = z
  .object({
    limit: z.number(),
    remaining: z.number(),
    resetAt: z.string().nullable(),
    observedAt: z.string(),
    pausedUntil: z.string(),
    pauseReason: z.enum(['rate-limit', 'outage']),
  })
  .partial()

export type ForgeLimits = z.infer<typeof limitsSchema>
