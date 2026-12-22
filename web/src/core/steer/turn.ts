import { type DecideIntent } from './intent'

export type SteerOutcome =
  | { kind: 'answer' }
  | { kind: 'comment'; body: string }
  | { kind: 'decide'; input: DecideIntent }
