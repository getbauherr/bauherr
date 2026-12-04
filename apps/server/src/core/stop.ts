import { mayDecide, NotAllowedToDecide, type Person } from './decide'
import { inLockedRecord, type Conn } from './conn'
import { advance, type AdvanceDeps } from './engine'
import { fold } from './fold'
import { canGoBack, foldOptions } from './lifecycle'
import { appendEvent, readEvents, readRecord } from './record/store'
import { releaseLive } from './run/leases'

export const STOP_TEXT = 'You stopped the run.'

export class NothingToStop extends Error {}

const releaseRuns = async (tx: Conn, recordId: number, person: Person, deps: AdvanceDeps, verb: string) => {
  const stored = await readRecord(tx, recordId)
  if (!mayDecide(person, stored.workspace)) {
    const who = `Person ${person.id} may not ${verb} a run of record ${recordId}`
    throw new NotAllowedToDecide(`${who}: ask a Bauherr of it.`)
  }
  const runs = await releaseLive(tx, recordId, deps.now)
  if (runs.length === 0) throw new NothingToStop(`Record ${recordId} has no run to ${verb}: reload the page.`)
  for (const run of runs) {
    const data = { stage: run.stage, runId: String(run.id) }
    await appendEvent(tx, recordId, { type: 'run.released', data, actor: 'owner', actorId: person.id })
  }
}

export const stopRun = async (recordId: number, person: Person, deps: AdvanceDeps): Promise<void> => {
  const config = await deps.configFor(recordId)
  await inLockedRecord(deps.payload, recordId, async (tx) => {
    await releaseRuns(tx, recordId, person, deps, 'stop')
    const state = fold(await readEvents(tx, recordId), foldOptions(config))
    const options = canGoBack(state) ? ['retry', 'back-to-brief', 'discard'] : ['retry', 'discard']
    const data = { reason: 'stopped', options, text: STOP_TEXT }
    await appendEvent(tx, recordId, { type: 'question.asked', data, actor: 'owner', actorId: person.id })
  })
  await advance(recordId, deps)
}

export const restartRun = async (recordId: number, person: Person, deps: AdvanceDeps): Promise<void> => {
  await inLockedRecord(deps.payload, recordId, (tx) => releaseRuns(tx, recordId, person, deps, 'restart'))
  await advance(recordId, deps)
}
