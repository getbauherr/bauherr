import type { BoardCard } from '../../../../core/views/board'
import { STAGE_NAMES, workerOf } from '../../lib/factory'
import { adoptedLine } from '../../lib/ticket'

const sessionOf = (run: BoardCard['run']): string | null => {
  if (run === null) return null
  return run.leasedBy === null ? `Queued for ${run.role}` : workerOf(run.leasedBy).name
}

const criteriaOf = (card: BoardCard): string | null =>
  card.criteria && (card.stage === 'verify' || card.stage === 'ship')
    ? `Criteria met: ${card.criteria.met} of ${card.criteria.total}`
    : null

const plainStep = (detail: string | null): string | null => {
  if (detail === null || !detail.startsWith('{')) return detail
  try {
    const step: unknown = JSON.parse(detail)
    return typeof step === 'object' && step !== null && 'text' in step && typeof step.text === 'string'
      ? step.text
      : detail
  } catch {
    return detail
  }
}

export const staleLine = (card: Pick<BoardCard, 'silentMinutes'>): string | null =>
  card.silentMinutes === null ? null : `no sign of life for ${card.silentMinutes} min`

export const backLine = (card: Pick<BoardCard, 'backFrom'>): string | null =>
  card.backFrom === null ? null : `back from ${STAGE_NAMES[card.backFrom.stage]}`

export const sinceOf = (card: Pick<BoardCard, 'enteredAt' | 'backFrom'>): string =>
  card.backFrom !== null && card.backFrom.at > card.enteredAt ? card.backFrom.at : card.enteredAt

export const captionOf = (card: BoardCard): string | null => {
  const adopted = card.adopted ? adoptedLine(card.adopted) : null
  const parts = [
    adopted,
    card.parkedReason,
    staleLine(card),
    backLine(card),
    plainStep(card.detail),
    criteriaOf(card),
    sessionOf(card.run),
  ].filter((part) => part !== null)
  return parts.length ? parts.join(' · ') : null
}
