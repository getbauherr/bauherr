export type RelatedTicket = { number: number; title: string; stage: string; recordId: number | null }

export type Parts = { done: number; total: number; tickets: RelatedTicket[] }

export type CardRelations = {
  blocks: RelatedTicket[]
  blockedBy: RelatedTicket[]
  parent: (RelatedTicket & { parts: Parts }) | null
  parts: Parts | null
}
