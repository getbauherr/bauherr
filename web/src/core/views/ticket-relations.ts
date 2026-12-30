export type { RelatedItem as RelatedTicket } from '@/api/generated/RelatedItem'
export type { Candidate } from '@/api/generated/Candidate'
export type { PartTicket } from '@/api/generated/PartTicket'
export type { TicketRelations } from '@/api/generated/TicketRelations'

export const RELATION_GROUPS = ['part-of', 'blocked-by', 'blocks', 'relates-to'] as const

export type RelationGroup = (typeof RELATION_GROUPS)[number]
