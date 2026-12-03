import { inLockedRecord } from './conn'
import { InvalidDecision, mayDecide, notPlanned, NotAllowedToDecide, type Person } from './decide'
import { runEffects } from './effects'
import { advance, type AdvanceDeps } from './engine'
import type { AppEvent } from './events'
import { fold } from './fold'
import { canArchive, foldOptions, type State } from './lifecycle'
import { closedByAdoptedPull } from './views/ticket-parts'
import { appendEvent, readEvents, readRecord } from './record/store'

type Plan = { events: AppEvent[]; allowed: (state: State) => boolean; refusal: string }

const VERBS = { archived: 'archived', discarded: 'discarded' } as const

const closing = (reason: 'archived' | 'discarded', note: string | undefined): Plan => ({
  events: [{ type: 'ticket.closed', data: { reason, ...(note === undefined ? {} : { note }) } }],
  allowed: canArchive,
  refusal: `Only a ticket before Ship that is still open can be ${VERBS[reason]}: reload the page.`,
})

const restoring: Plan = {
  events: [{ type: 'ticket.restored', data: {} }],
  allowed: (state) => state.closed === 'archived' || state.closed === 'closed-on-forge',
  refusal: 'Only an archived or forge-closed ticket can be restored: reload the page.',
}

const inState = async (deps: AdvanceDeps, recordId: number, person: Person, plan: Plan) => {
  const stored = await readRecord(deps.payload, recordId)
  if (!mayDecide(person, stored.workspace)) {
    throw new NotAllowedToDecide(`Person ${person.id} may not decide on record ${recordId}: ask a Bauherr of it.`)
  }
  const state = fold(await readEvents(deps.payload, recordId), foldOptions(await deps.configFor(recordId)))
  if (!plan.allowed(state)) throw new InvalidDecision(plan.refusal)
  if (plan === restoring && state.closed === 'closed-on-forge' && (await closedByAdoptedPull(deps.payload, stored))) {
    throw new InvalidDecision('The pull request was closed on the forge: reopen it there and the ticket follows.')
  }
}

const append = async (deps: AdvanceDeps, recordId: number, person: Person, plan: Plan): Promise<void> => {
  const config = await deps.configFor(recordId)
  await inLockedRecord(deps.payload, recordId, async (tx) => {
    const state = fold(await readEvents(tx, recordId), foldOptions(config))
    if (!plan.allowed(state)) return
    for (const event of plan.events) await appendEvent(tx, recordId, { ...event, actor: 'owner', actorId: person.id })
  })
}

const dropWith = async (
  reason: 'archived' | 'discarded',
  recordId: number,
  person: Person,
  deps: AdvanceDeps,
  note?: string,
): Promise<void> => {
  const plan = closing(reason, note)
  await inState(deps, recordId, person, plan)
  await append(deps, recordId, person, plan)
  await advance(recordId, deps)
  await runEffects(deps, recordId, notPlanned(reason === 'archived' ? 'Archived' : 'Discarded', person, note))
}

export const archive = (recordId: number, person: Person, deps: AdvanceDeps, note?: string): Promise<void> =>
  dropWith('archived', recordId, person, deps, note)

export const discard = (recordId: number, person: Person, deps: AdvanceDeps, note?: string): Promise<void> =>
  dropWith('discarded', recordId, person, deps, note)

export const restore = async (recordId: number, person: Person, deps: AdvanceDeps): Promise<void> => {
  await inState(deps, recordId, person, restoring)
  await runEffects(deps, recordId, [{ kind: 'reopen' }])
  await append(deps, recordId, person, restoring)
  await advance(recordId, deps)
}
