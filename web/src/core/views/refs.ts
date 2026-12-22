import { type Stage } from '../events'

export type TicketRef = { recordId: number; number: number; title: string; stage: Stage }

export type Sigil = '#' | '!'

export type TicketRefs = { byId: Record<string, TicketRef>; byMention: Record<string, TicketRef> }

const mentionKey = (repo: string, number: number, sigil: Sigil): string => `${repo}${sigil}${number}`

export const resolveMention = (
  refs: TicketRefs,
  repo: string,
  number: number,
  sigil: Sigil = '#',
): TicketRef | null =>
  refs.byMention[mentionKey(repo, number, sigil)] ?? null
