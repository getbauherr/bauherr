import { z } from 'zod'

export const LOW_BUDGET = 0.2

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

export const isLowBudget = (limits: ForgeLimits, now: Date): boolean =>
  limits.limit !== undefined &&
  limits.remaining !== undefined &&
  limits.limit > 0 &&
  limits.remaining / limits.limit < LOW_BUDGET &&
  (limits.resetAt == null || new Date(limits.resetAt) > now)
