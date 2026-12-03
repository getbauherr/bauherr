import { mayDecide, NotAllowedToDecide, type Person } from './decide'
import { inLockedRecord } from './conn'
import { advance, type AdvanceDeps } from './engine'
import { fold } from './fold'
import { canGoBack, foldOptions } from './lifecycle'
import { appendEvent, readEvents, readRecord } from './record/store'
import { releaseLive } from './run/leases'

export const STOP_TEXT = 'You stopped the run.'

export class NothingToStop extends Error {}

export const stopRun = async (recordId: number, person: Person, deps: AdvanceDeps): Promise<void> => {
  const config = await deps.configFor(recordId)
  await inLockedRecord(deps.payload, recordId, async (tx) => {
    const stored = await readRecord(tx, recordId)
    if (!mayDecide(person, stored.workspace)) {
      throw new NotAllowedToDecide(`Person ${person.id} may not stop a run of record ${recordId}: ask a Bauherr of it.`)
    }
    const runs = await releaseLive(tx, recordId, deps.now)
    if (runs.length === 0) throw new NothingToStop(`Record ${recordId} has no run to stop: reload the page.`)
    for (const run of runs) {
      const data = { stage: run.stage, runId: String(run.id) }
      await appendEvent(tx, recordId, { type: 'run.released', data, actor: 'owner', actorId: person.id })
    }
    const state = fold(await readEvents(tx, recordId), foldOptions(config))
    const options = canGoBack(state) ? ['retry', 'back-to-brief', 'discard'] : ['retry', 'discard']
    const data = { reason: 'stopped', options, text: STOP_TEXT }
    await appendEvent(tx, recordId, { type: 'question.asked', data, actor: 'owner', actorId: person.id })
  })
  await advance(recordId, deps)
}
