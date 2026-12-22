import { type Opening, type Outcome, type RetroState } from './schema'

export type Retro = {
  id: number
  workspace: number
  product: number
  from: string
  to: string
  label: string
  state: RetroState
  agreed: string[]
  opening: Opening | null
  outcome: Outcome | null
  createdBy: string
  at: string
}
