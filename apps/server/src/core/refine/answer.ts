import type { Payload } from 'payload'
import { z } from 'zod'
import { OWN_ANSWER_MAX, storeAnswers } from '../answers'
import { inLockedRecord } from '../conn'
import { InvalidDecision, mayDecide, NotAllowedToDecide, type Person } from '../decide'
import { OWN_ANSWER } from '../decisions'
import type { RefineFrom } from '../events'
import type { Decision } from '../record/schema'
import { readEvents, readRecord, type StoredRecord } from '../record/store'
import { latestHtmlMockup } from './mockup'
import { refinementOf } from './view'

export const answerInput = z
  .object({
    recordId: z.number().int().positive(),
    decisionId: z.string().min(1),
    option: z.string().min(1).optional(),
    own: z.string().trim().min(1).max(OWN_ANSWER_MAX).optional(),
    ref: z.string().min(1).optional(),
  })
  .refine((given) => (given.option === undefined) !== (given.own === undefined), 'give an option or an own answer')

export type AnswerInput = z.infer<typeof answerInput>

export const pinInput = z.object({
  recordId: z.number().int().positive(),
  attachment: z.number().int().positive(),
  x: z.number().min(0).max(100),
  y: z.number().min(0).max(100),
  text: z.string().trim().min(1).max(OWN_ANSWER_MAX),
})

export type PinInput = z.infer<typeof pinInput>

const assertBriefOpen = (stored: StoredRecord, person: Person): void => {
  if (!mayDecide(person, stored.workspace)) {
    throw new NotAllowedToDecide(`Person ${person.id} may not decide on record ${stored.id}: ask a Bauherr of it.`)
  }
  if (stored.card?.card !== 'brief') {
    throw new InvalidDecision('The ticket is not waiting on a Brief decision: reload the page.')
  }
}

const openDecision = (stored: StoredRecord, input: AnswerInput): Decision => {
  const decision = stored.record.decisions.find((candidate) => candidate.id === input.decisionId)
  if (!decision || decision.answer !== undefined) {
    throw new InvalidDecision(`${input.decisionId} is not an open question of this Brief: reload the page.`)
  }
  if (input.option !== undefined && !decision.options.some((option) => option.id === input.option)) {
    throw new InvalidDecision(`${input.option} is not an option of ${decision.id}: pick one of its options.`)
  }
  return decision
}

const textOf = (decision: Decision, input: AnswerInput): string =>
  input.own ?? decision.options.find((option) => option.id === input.option)?.label ?? input.option ?? OWN_ANSWER

export const answerDecision = async (
  payload: Payload,
  person: Person,
  input: AnswerInput,
  now: Date,
): Promise<RefineFrom> =>
  inLockedRecord(payload, input.recordId, async (tx) => {
    const stored = await readRecord(tx, input.recordId)
    assertBriefOpen(stored, person)
    const decision = openDecision(stored, input)
    const answers = {
      options: input.option === undefined ? {} : { [decision.id]: input.option },
      own: input.own === undefined ? {} : { [decision.id]: input.own },
    }
    await storeAnswers(tx, input.recordId, stored, answers, now)
    const ref = input.ref ?? decision.part
    return {
      kind: input.own === undefined ? 'answer' : 'own',
      text: textOf(decision, input),
      decisionId: decision.id,
      ...(ref === undefined ? {} : { ref }),
    } satisfies RefineFrom
  })

export const pinFrom = async (
  payload: Payload,
  person: Person,
  input: PinInput,
): Promise<RefineFrom> => {
  const stored = await readRecord(payload, input.recordId)
  assertBriefOpen(stored, person)
  const latest = await latestHtmlMockup(payload, input.recordId)
  if (!latest || latest.id !== input.attachment) {
    throw new InvalidDecision('That mockup has a newer version: reload the page and comment on it.')
  }
  const { pins } = refinementOf(await readEvents(payload, input.recordId))
  const n = Math.max(0, ...pins.map((pin) => pin.n)) + 1
  return { kind: 'pin', text: input.text, pin: { n, attachment: input.attachment, x: input.x, y: input.y } }
}

export const retryFrom = async (
  payload: Payload,
  person: Person,
  recordId: number,
  failedId: number,
): Promise<RefineFrom> => {
  const stored = await readRecord(payload, recordId)
  assertBriefOpen(stored, person)
  const failure = refinementOf(await readEvents(payload, recordId)).failed.find((entry) => entry.id === failedId)
  if (!failure) throw new InvalidDecision('That refinement already went through: reload the page.')
  return failure.from
}
