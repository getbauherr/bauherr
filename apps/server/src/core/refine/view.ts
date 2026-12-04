import type { RefineFrom } from '../events'
import type { StoredEvent } from '../record/store'
import type { Mark } from './patch'
import { refLabel } from './refs'

export type RefineTurnView = {
  id: number
  at: string
  owner: { text: string; ref: string | null }
  reply: string
  refs: string[]
  status: 'ask' | 'done' | 'rewrite'
  changes: string[]
}

export type FailedTurnView = { id: number; at: string; from: RefineFrom; reason: string; unreachable: boolean }

export const isQuestion = (from: RefineFrom): boolean => from.kind === 'own' && from.text.trim().endsWith('?')

export type PinView = { n: number; attachment: number; x: number; y: number; text: string }

export type RefinementView = {
  turns: RefineTurnView[]
  failed: FailedTurnView[]
  topics: string[] | null
  marks: Mark[]
  changes: string[]
  pins: PinView[]
}

export const NO_REFINEMENT: RefinementView = { turns: [], failed: [], topics: null, marks: [], changes: [], pins: [] }

const restarts = (event: StoredEvent): boolean =>
  event.type === 'brief.submitted' || event.type === 'brief.changes-requested'

const currentOf = (events: StoredEvent[]): StoredEvent[] => {
  const start = events.findLastIndex(restarts)
  return start < 0 ? events : events.slice(start + 1)
}

export const refChipOf = (from: RefineFrom): string | null => {
  if (from.pin) return `pin${from.pin.n}`
  return from.ref ?? null
}

const sameSource = (a: RefineFrom, b: RefineFrom): boolean =>
  a.pin ? a.pin.n === b.pin?.n : a.decisionId === b.decisionId

const pinOf = (from: RefineFrom): PinView[] =>
  from.pin ? [{ n: from.pin.n, attachment: from.pin.attachment, x: from.pin.x, y: from.pin.y, text: from.text }] : []

const unique = (items: string[]): string[] => [...new Set(items)]

export const refinementOf = (all: StoredEvent[]): RefinementView => {
  const events = currentOf(all)
  const turns: RefineTurnView[] = []
  const failed: FailedTurnView[] = []
  const pins = new Map<number, PinView>()
  let marks: Mark[] = []
  let topics: string[] | null = null
  const changes: string[] = []
  for (const event of events) {
    if (event.type !== 'brief.refined' && event.type !== 'brief.refine-failed') continue
    for (const pin of pinOf(event.data.from)) pins.set(pin.n, pin)
    if (event.type === 'brief.refine-failed') {
      failed.push({
        id: event.id,
        at: event.createdAt,
        from: event.data.from,
        reason: event.data.reason,
        unreachable: event.data.unreachable === true,
      })
      continue
    }
    const { from } = event.data
    const open = failed.findIndex((entry) => sameSource(entry.from, from))
    if (open >= 0) failed.splice(open, 1)
    turns.push({
      id: event.id,
      at: event.createdAt,
      owner: { text: from.text, ref: refChipOf(from) },
      reply: event.data.reply,
      refs: event.data.refs,
      status: event.data.status,
      changes: event.data.changes,
    })
    marks = event.data.marks
    topics = event.data.topics
    changes.push(...event.data.changes)
  }
  return { turns, failed, topics, marks, changes: unique(changes), pins: [...pins.values()] }
}

export const changeSentence = (changes: string[]): string => {
  if (changes.length === 0) return 'Nothing open. The Brief stands as drafted.'
  const count = (verb: string) => changes.filter((change) => change.startsWith(`${verb}:`)).length
  const parts = [
    ...(count('Added') > 0 ? [`${count('Added')} added`] : []),
    ...(count('Changed') > 0 ? [`${count('Changed')} changed`] : []),
    ...(count('Removed') > 0 ? [`${count('Removed')} removed`] : []),
  ]
  return `Nothing open. Since the first draft: ${parts.join(', ')}.`
}

export const chipLabels = (refs: string[]): { ref: string; label: string }[] =>
  refs.map((ref) => ({ ref, label: refLabel(ref) }))
