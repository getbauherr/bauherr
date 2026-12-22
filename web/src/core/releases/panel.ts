import { type ReleaseRun, type RunOption } from './run-steps'
import type { Bump } from './version'

type StepStatus = 'done' | 'doing' | 'todo' | 'failed'

export type RunStepView = { id: string; label: string; status: StepStatus; link: string | null }

export type RunView = {
  id: number
  version: string
  state: ReleaseRun['state']
  steps: RunStepView[]
  question: { text: string; options: readonly RunOption[] } | null
}

export type ReleasePanel = {
  proposal: { version: string | null; bump: Bump }
  refusal: string | null
  sha: string
  since: string | null
  changes: number
  run: RunView | null
}
