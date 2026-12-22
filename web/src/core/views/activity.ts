import type { Actor, EventType, Stage } from '../events'
import { type TimelineKind, type TimelineTone } from './timeline'

export type EventView = {
  id: number
  type: EventType
  actor: Actor
  at: string
  label: string
  kind: TimelineKind
  tone: TimelineTone
  state: string | null
  enters: Stage | null
}
