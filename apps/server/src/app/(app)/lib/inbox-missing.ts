import { NOTE_MAX } from '../../../core/limits'
import type { TicketRecord } from '../../../core/record/schema'
import { isQuestion, type FailedTurnView } from '../../../core/refine/view'

export type MissingModel = { count: number; retryIds: number[]; sendBackNote: string }

const lineOf = (record: TicketRecord, entry: FailedTurnView): string => {
  if (isQuestion(entry.from)) return `- You asked, not answered yet: ${entry.from.text}`
  const asked = record.decisions.find((decision) => decision.id === entry.from.decisionId)?.question
  return `- ${asked === undefined ? '' : `${asked} `}Your answer: ${entry.from.text}`
}

export const missingOf = (record: TicketRecord, failed: FailedTurnView[]): MissingModel | null => {
  if (failed.length === 0) return null
  const head = 'The factory could not work these answers into the Brief. Rewrite it with all of them:'
  return {
    count: failed.length,
    retryIds: failed.map((entry) => entry.id),
    sendBackNote: [head, ...failed.map((entry) => lineOf(record, entry))].join('\n').slice(0, NOTE_MAX),
  }
}

export const missingHeadline = ({ count }: MissingModel): string => {
  const them = count === 1 ? 'it' : 'them'
  return `The factory could not work in ${count} of your answers, so the Brief does not reflect ${them} yet.`
}

export const MISSING_REASON =
  'Send it back and a session rewrites the Brief with all your answers, or try the factory again.'
