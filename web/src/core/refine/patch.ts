import { z } from 'zod'

export const MARK_KINDS = ['changed', 'added', 'removed'] as const

export const markSchema = z.object({
  part: z.enum(['goal', 'mockups', 'flow', 'criteria', 'plan', 'risk', 'out']),
  ref: z.string().min(1),
  kind: z.enum(MARK_KINDS),
  old: z.string().optional(),
})

export type Mark = z.infer<typeof markSchema>
