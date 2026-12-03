import type { ClosedAs, NoSession } from '../../../core/views/rows'
import type { TicketStatus } from '../../../core/views/status'
import { CLOSED_WORDS, STATUS_WORDS } from '../lib/status-words'
import { WordBadge } from './WordBadge'

type Props = { status: TicketStatus; closedAs?: ClosedAs | null; noSession?: NoSession | null }

export function StatusChip({ status, closedAs, noSession }: Props) {
  const base = STATUS_WORDS[status]
  if (closedAs) return <WordBadge word={{ ...base, word: CLOSED_WORDS[closedAs] }} />
  return <WordBadge word={noSession ? { ...base, word: `No ${noSession.role} connected` } : base} />
}
