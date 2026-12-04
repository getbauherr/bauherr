import { inLockedRecord } from './conn'
import { DecisionError, droppedOf } from './decide'
import { BACK_TO_BRIEF, DROP_CRITERIA } from './decisions'
import { advance, type AdvanceDeps } from './engine'
import type { Suggestion } from './events'
import { canGoBack, fold, foldOptions, type State } from './lifecycle'
import { appendEvent, readEvents, readRecord } from './record/store'
import { release } from './run/leases'
import { readRun } from './run/store'

export type AgentQuestion = { text: string; options: string[]; suggestion?: Suggestion }

export class SuggestionRefused extends DecisionError {}

export const PARKED_OPTIONS = ['resume', 'discard']

const raise = async (
  runId: number,
  token: string,
  data: { reason: string; options: string[]; text: string; suggestion?: Suggestion },
  deps: AdvanceDeps,
): Promise<void> => {
  const run = await readRun(deps.payload, runId)
  await inLockedRecord(deps.payload, run.recordId, async (tx) => {
    await release(tx, runId, token, deps.now)
    await appendEvent(tx, run.recordId, { type: 'question.asked', data, actor: 'agent' })
    const released = { stage: run.stage, runId: String(run.id) }
    await appendEvent(tx, run.recordId, { type: 'run.released', data: released, actor: 'factory' })
  })
  await advance(run.recordId, deps)
}

const assertStage = (suggestion: Suggestion, state: State): void => {
  const { choice, criteria } = suggestion
  if (choice !== DROP_CRITERIA && criteria !== undefined) {
    throw new SuggestionRefused(`Only ${DROP_CRITERIA} names criteria: leave criteria out of ${choice}.`)
  }
  if (choice === BACK_TO_BRIEF && !canGoBack(state)) {
    throw new SuggestionRefused(
      'back-to-brief is not possible at this stage: suggest another action or ask in plain options.',
    )
  }
  if (choice !== BACK_TO_BRIEF && !(state.stage === 'verify' && state.patch !== null)) {
    throw new SuggestionRefused(`${choice} is only possible in Verify with a pull request: suggest another action.`)
  }
}

const assertSuggestible = async (runId: number, suggestion: Suggestion, deps: AdvanceDeps): Promise<void> => {
  const { recordId } = await readRun(deps.payload, runId)
  const { record } = await readRecord(deps.payload, recordId)
  const state = fold(await readEvents(deps.payload, recordId), foldOptions(await deps.configFor(recordId)))
  assertStage(suggestion, state)
  if (suggestion.choice !== DROP_CRITERIA) return
  const { criteria } = suggestion
  droppedOf({ ask: 'question:agent', choice: DROP_CRITERIA, seq: 0, ...(criteria && { criteria }) }, record)
}

export const askOwner = async (
  runId: number,
  token: string,
  question: AgentQuestion,
  deps: AdvanceDeps,
): Promise<void> => {
  const { suggestion } = question
  if (suggestion !== undefined) await assertSuggestible(runId, suggestion, deps)
  const data = { reason: 'agent', options: question.options, text: question.text }
  await raise(runId, token, { ...data, ...(suggestion === undefined ? {} : { suggestion }) }, deps)
}

export const parkOnNeed = (runId: number, token: string, need: string, deps: AdvanceDeps): Promise<void> =>
  raise(runId, token, { reason: 'parked', options: PARKED_OPTIONS, text: need }, deps)
