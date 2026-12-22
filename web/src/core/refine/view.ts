import type { RefineFrom } from '../events'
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
