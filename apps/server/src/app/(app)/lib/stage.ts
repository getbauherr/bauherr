import { STAGES, type Stage } from '../../../core/events'
import type { TicketView } from '../../../core/views/ticket'
import { waitingTab } from './ticket'

export const STEPS: Stage[] = STAGES.filter((stage) => stage !== 'done')

export const ADOPTED_STEPS: Stage[] = STEPS.filter((stage) => stage !== 'intake' && stage !== 'build')

export const stepsOf = (view: Pick<TicketView, 'adopted'>): Stage[] => (view.adopted ? ADOPTED_STEPS : STEPS)

export const parseStage = (raw: string | undefined): Stage | null => STEPS.find((stage) => stage === raw) ?? null

type Placed = Pick<TicketView, 'card' | 'stage' | 'record' | 'adopted'>

const atOrFirst = (stage: Stage, steps: Stage[]): Stage => (steps.includes(stage) ? stage : (steps[0] ?? 'verify'))

const currentOf = (view: Placed): Stage => atOrFirst(view.stage === 'done' ? 'ship' : view.stage, stepsOf(view))

export const waitingStage = (view: Placed): Stage | null => {
  const tab = waitingTab(view)
  if (tab === null) return null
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

const LEGACY: Record<string, Stage | null> = { brief: 'brief', result: 'verify', activity: null }

export const legacyStage = (tab: string | undefined, view: Placed): Stage | null => {
  if (tab === undefined || !(tab in LEGACY)) return null
  return LEGACY[tab] ?? currentOf(view)
}

type Shown = Pick<TicketView, 'stage' | 'record'>

export const showsPanel = (view: Shown, stage: Stage, waits: Stage | null): boolean => {
  if (stage === 'brief') return true
  if (stage === 'intake') return view.stage === 'intake'
  if (stage === 'verify' && view.record.result !== null) return true
  return waits === stage && (stage === 'build' || stage === 'verify')
}

export const panelTab = (view: Shown, stage: Stage): 'brief' | 'result' =>
  stage === 'verify' && view.record.result !== null ? 'result' : 'brief'
