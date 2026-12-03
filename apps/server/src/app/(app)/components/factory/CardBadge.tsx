import type { BoardCard } from '../../../../core/views/board'
import { CLOSED_WORDS, STATUS_WORDS, type StatusWord } from '../../lib/status-words'
import { WordBadge } from '../WordBadge'

type Rule = [(card: BoardCard) => boolean, (card: BoardCard) => StatusWord]

const RULES: Rule[] = [
  [
    (card) => card.closedAs !== null,
    (card) => ({ word: CLOSED_WORDS[card.closedAs ?? 'closed-on-forge'], tone: 'muted' }),
  ],
  [(card) => card.stage === 'done', () => ({ word: 'Merged', tone: 'ok' })],
  [(card) => card.state === 'stuck', () => ({ word: 'Failed', tone: 'destructive' })],
  [(card) => card.status === 'result-ready', () => ({ word: 'Ready', tone: 'ok' })],
  [(card) => card.state === 'owner', () => ({ word: 'Needs you', tone: 'warn' })],
  [(card) => card.silentMinutes !== null, () => ({ word: 'Stale', tone: 'warn' })],
  [(card) => card.state === 'agents' && card.run?.leasedBy != null, () => ({ word: 'Running', tone: 'accent' })],
  [
    (card) => card.noSession !== null || card.state === 'agents',
    () => ({ word: 'Queued', tone: 'muted', mark: 'clock' }),
  ],
]

const wordOf = (card: BoardCard): StatusWord => {
  const rule = RULES.find(([matches]) => matches(card))
  return rule ? rule[1](card) : { ...STATUS_WORDS[card.status], mark: undefined, tone: 'muted' }
}

export function CardBadge({ card }: { card: BoardCard }) {
  return <WordBadge word={wordOf(card)} />
}
