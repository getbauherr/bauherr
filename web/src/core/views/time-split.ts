export type { Split } from '@/api/generated/Split'
export type { Stay } from '@/api/generated/Stay'
export type { TicketTime } from '@/api/generated/TicketTime'

export const PARTS = ['agent', 'you', 'ci', 'queued'] as const

export type Part = (typeof PARTS)[number]
