import type { ForgeLimits } from '@/api/generated/ForgeLimits'

export type { ForgeLimits }

export const LOW_BUDGET = 0.2

export const isLowBudget = (limits: ForgeLimits, now: Date): boolean =>
  limits.limit !== undefined &&
  limits.remaining !== undefined &&
  limits.limit > 0 &&
  limits.remaining / limits.limit < LOW_BUDGET &&
  (limits.resetAt == null || new Date(limits.resetAt) > now)
