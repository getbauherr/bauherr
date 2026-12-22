export const RELATION_GROUPS = ['part-of', 'blocked-by', 'blocks', 'relates-to'] as const

export type RelationGroup = (typeof RELATION_GROUPS)[number]

export type RelatedTicket = {
  itemId: number
  number: number
  title: string
  stage: string
  open: boolean
  recordId: number | null
}

export type Candidate = { itemId: number; number: number; title: string }

export type PartTicket = RelatedTicket & { finished: boolean }

export type TicketRelations = {
  itemId: number
  groups: Record<RelationGroup, RelatedTicket[]>
  parts: { done: number; total: number; tickets: PartTicket[] }
}
