import type { RequestQuestion } from './questions'
import { type DraftFile, type DraftState } from './store'

export type DraftView = {
  state: DraftState
  type: string | null
  typeWord: string
  title: string
  fields: { key: string; label: string; value: string }[]
  missing: string[]
  complete: boolean
  questions: RequestQuestion[]
  files: DraftFile[]
  offer: { number: number; title: string; url: string } | null
  joined: { number: number; title: string; url: string } | null
  answer: string | null
  issueNumber: number | null
  rounds: number
}
