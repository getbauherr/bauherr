import { STAGES, type EventType, type Stage } from '../events'
import type { TicketRow } from './rows'
import { AGENT_SILENCE_MS, STAGE_ENTRY } from './sql'

export type Progress = { step: number; of: number }
export type BackMove = { from: Stage; at: Date }
export type StageEvent = { type: string; at: Date }

const MINUTE_MS = 60_000
const EXTRA_TYPES = ['brief.submitted', 'brief.changes-requested']
export const MOVE_TYPES = [...Object.keys(STAGE_ENTRY), ...EXTRA_TYPES]

export const progressOf = (planStep: number | null, planSteps: number): Progress | null =>
  planStep === null || planSteps === 0 ? null : { step: Math.min(planStep, planSteps), of: planSteps }

export const silentMinutesOf = (silentMs: number | null): number | null =>
  silentMs === null || silentMs < AGENT_SILENCE_MS ? null : Math.floor(silentMs / MINUTE_MS)

const targetOf = (type: string, adopted: boolean, approved: boolean): Stage | null => {
  if (type === 'brief.approved') return adopted ? 'verify' : 'build'
  if (type === 'verify.changes') return adopted ? null : 'build'
  if (type === 'result.sent-back') return adopted ? 'verify' : 'build'
  if (type === 'brief.changes-requested') return approved ? 'brief' : null
  return STAGE_ENTRY[type as EventType] ?? null
}

export const backMoveOf = (events: StageEvent[], adopted: boolean): (BackMove & { now: Stage }) | null => {
  let at: Stage = 'intake'
  let approved = false
  let back: BackMove | null = null
  for (const event of events) {
    const target = targetOf(event.type, adopted, approved)
    if (event.type === 'brief.approved') approved = true
    if (event.type === 'brief.submitted' || event.type === 'brief.changes-requested') approved = false
    if (target === null || target === at) continue
    back = STAGES.indexOf(target) < STAGES.indexOf(at) ? { from: at, at: event.at } : null
    at = target
  }
  return back && { ...back, now: at }
}

export const backFromOf = (row: Pick<TicketRow, 'moves' | 'adopted' | 'stage'>): BackMove | null => {
  const move = backMoveOf(row.moves, row.adopted !== null)
  return move?.now === row.stage ? { from: move.from, at: move.at } : null
}
