import type { HeldItem } from '../../../../core/intake/held'
import type { BoardCard } from '../../../../core/views/board'
import type { StageStat } from '../../../../core/views/stats'

const WEEK_MS = 7 * 24 * 3600 * 1000

export const mergedThisWeek = (cards: BoardCard[]): BoardCard[] => {
  const since = Date.now() - WEEK_MS
  return cards.filter((card) => !card.closedAs && Date.parse(card.enteredAt) >= since)
}

type Lane = { stat: StageStat; cards: BoardCard[]; held: HeldItem[]; parked: BoardCard[]; total: number }

export const countOf = ({ stat, cards, held, parked, total }: Lane): number =>
  stat.stage === 'done' ? mergedThisWeek(cards).length : total + held.length + parked.length

export const countLabel = (stage: string, count: number): string =>
  stage === 'done' ? `${count} this week` : String(count)
