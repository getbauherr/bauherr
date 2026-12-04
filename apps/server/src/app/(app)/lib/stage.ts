import { STAGES, type Stage } from '../../../core/events'
import type { TicketView } from '../../../core/views/ticket'
import { waitingTab } from './ticket'

export const STEPS: Stage[] = STAGES.filter((stage) => stage !== 'done')

export const ADOPTED_STEPS: Stage[] = STEPS.filter((stage) => stage !== 'intake' && stage !== 'build')

export const stepsOf = (view: Pick<TicketView, 'adopted'>): Stage[] => (view.adopted ? ADOPTED_STEPS : STEPS)

export const parseStage = (raw: string | undefined): Stage | null => STEPS.find((stage) => stage === raw) ?? null

type Placed = Pick<TicketView, 'card' | 'stage' | 'record' | 'adopted'> & Partial<Pick<TicketView, 'failures'>>

const atOrFirst = (stage: Stage, steps: Stage[]): Stage => (steps.includes(stage) ? stage : (steps[0] ?? 'verify'))

const mergeFailed = (view: Partial<Pick<TicketView, 'card' | 'failures'>>): boolean =>
  view.card?.reason === 'failed-runs' && view.failures?.at(-1)?.stage === 'ship'

const currentOf = (view: Placed): Stage =>
  atOrFirst(view.stage === 'done' || mergeFailed(view) ? 'ship' : view.stage, stepsOf(view))

export const waitingStage = (view: Placed): Stage | null => {
  const tab = waitingTab(view)
  if (tab === null) return null
  if (mergeFailed(view)) return 'ship'
  if (tab === 'result') return 'verify'
  return view.card?.card === 'brief' ? 'brief' : currentOf(view)
}

export const defaultStage = (view: Placed): Stage =>
  waitingStage(view) ?? currentOf(view)

export const selectStage = (view: Placed, raw: string | undefined): Stage => {
  const asked = parseStage(raw)
  return asked !== null && stepsOf(view).includes(asked) ? asked : defaultStage(view)
}

export const stageHref = (recordId: number, stage: Stage | null = null): string =>
  stage === null ? `/tickets/${recordId}` : `/tickets/${recordId}?stage=${stage}`

type Shown = Pick<TicketView, 'stage' | 'record'> & Partial<Pick<TicketView, 'card' | 'failures'>>

export const showsPanel = (view: Shown, stage: Stage, waits: Stage | null): boolean => {
  if (stage === 'brief') return true
  if (stage === 'intake') return view.stage === 'intake'
  if (stage === 'verify' && view.record.result !== null) return true
  return waits === stage && stage !== 'done'
}

export const panelTab = (view: Shown, stage: Stage): 'brief' | 'result' => {
  const holdsResult = stage === 'verify' || (stage === 'ship' && mergeFailed(view))
  return holdsResult && view.record.result !== null ? 'result' : 'brief'
}
