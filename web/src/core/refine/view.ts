import type { RefineFrom } from '../events'
import { refLabel } from './refs'
export type { RefineTurnView } from '@/api/generated/RefineTurnView'
export type { FailedTurnView } from '@/api/generated/FailedTurnView'
export type { PinView } from '@/api/generated/PinView'
import type { RefinementView } from '@/api/generated/RefinementView'

export type { RefinementView }

export const isQuestion = (from: RefineFrom): boolean => from.kind === 'own' && from.text.trim().endsWith('?')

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
