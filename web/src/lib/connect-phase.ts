export type Phase = 1 | 2 | 3 | 4

export type StepState = 'done' | 'current' | 'waiting'

export const stepState = (step: Phase, phase: Phase): StepState => {
  if (phase === 4 || step < phase) return 'done'
  return step === phase ? 'current' : 'waiting'
}
