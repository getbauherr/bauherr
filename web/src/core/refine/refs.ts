import { z } from 'zod'

export const REF_PATTERN = /^(goal|risk|out|mockups|flow|c[1-9][0-9]*|step[1-7]|pin[1-9][0-9]*)$/

export const refSchema = z.string().regex(REF_PATTERN)

export type Ref = z.infer<typeof refSchema>

export const PARTS = ['goal', 'mockups', 'flow', 'criteria', 'plan', 'risk', 'out'] as const

export type RefPart = (typeof PARTS)[number]

const FIXED: Record<string, string> = {
  goal: 'Goal',
  risk: 'Risk',
  out: 'Out of scope',
  mockups: 'Mockup',
  flow: 'Flow',
}

export const refLabel = (ref: string): string => {
  const fixed = FIXED[ref]
  if (fixed !== undefined) return fixed
  if (ref.startsWith('step')) return `Plan step ${ref.slice(4)}`
  if (ref.startsWith('pin')) return `Mockup, pin ${ref.slice(3)}`
  return ref.toUpperCase()
}

export const partOf = (ref: string): RefPart => {
  if (ref.startsWith('step')) return 'plan'
  if (ref.startsWith('pin')) return 'mockups'
  if (ref.startsWith('c')) return 'criteria'
  return PARTS.find((part) => part === ref) ?? 'goal'
}

export const stepRef = (position: number): Ref => `step${position}`

export const displayRef = (part: string, ref: string): string => {
  const [, original] = ref.split('-removed-')
  if (original === undefined) return ref
  return part === 'plan' ? stepRef(Number(original)) : 'out'
}
