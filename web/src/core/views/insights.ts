import { type Part, type Split, type Stay } from './time-split'

export type StageTime = { stage: Stay['stage']; stays: number; seconds: number; split: Split }

export type LargestWait = { part: Exclude<Part, 'agent'>; stage: Stay['stage'] }

export type TimeSummary = {
  done: number
  medianSeconds: number | null
  verifyRoundsPerTicket: number | null
  verifyRoundsMedian: number | null
  moreThanOneRoundShare: number | null
  sentBackShare: number | null
  stages: StageTime[]
  largestWait: LargestWait | null
  sentence: string | null
}
