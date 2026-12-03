import type { Conn } from './conn'
import { OWN_ANSWER } from './decisions'
import { patchRecord } from './record/store'
import type { Decision as OpenDecision, TicketRecord } from './record/schema'

export type Answers = Record<string, string>
export type OwnAnswers = Record<string, string>

export const OWN_ANSWER_MAX = 300

const withAnswer = (decision: OpenDecision, option: string, now: Date, text?: string): OpenDecision => ({
  ...decision,
  answer: option,
  ...(text === undefined ? {} : { text }),
  by: 'owner',
  at: now.toISOString(),
})

const decisionProblem = (decision: OpenDecision, given?: string, text?: string): string | null => {
  if (given !== undefined && text !== undefined) {
    return `Decision ${decision.id} has an option and an own answer: give only one of them.`
  }
  if (text !== undefined) {
    const fits = text !== '' && text.length <= OWN_ANSWER_MAX
    return fits ? null : `The own answer of ${decision.id} must have 1 to ${OWN_ANSWER_MAX} characters: fix it.`
  }
  if (given === undefined) return `Decision ${decision.id} is open: answer it with one of its options.`
  return decision.options.some((o) => o.id === given)
    ? null
    : `${given} is not an option of ${decision.id}: pick one of its options.`
}

export const answersProblem = (record: TicketRecord, answers: Answers, own: OwnAnswers = {}): string | null => {
  const open = record.decisions.filter((d) => d.answer === undefined)
  const unknown = [...Object.keys(answers), ...Object.keys(own)].filter((id) => !open.some((d) => d.id === id))
  if (unknown.length > 0) {
    return `${unknown.join(', ')} is not an open decision of this Brief: answer only its open decisions.`
  }
  for (const decision of open) {
    const problem = decisionProblem(decision, answers[decision.id], own[decision.id]?.trim())
    if (problem !== null) return problem
  }
  return null
}

export const storeAnswers = async (
  tx: Conn,
  recordId: number,
  stored: { version: number; record: TicketRecord },
  answers: { options: Answers; own: OwnAnswers },
  now: Date,
): Promise<void> => {
  const decisions = stored.record.decisions.map((d) => {
    const text = answers.own[d.id]?.trim()
    if (text !== undefined) return withAnswer(d, OWN_ANSWER, now, text)
    const given = answers.options[d.id]
    return given === undefined ? d : withAnswer(d, given, now)
  })
  await patchRecord(tx, recordId, {
    expectedVersion: stored.version,
    writes: ['decisions'],
    patch: { decisions },
    by: { stage: 'brief', runId: 'owner' },
  })
}
