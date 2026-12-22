export type DecideIntent = {
  recordId: number
  ask: string
  seq: number
  choice: string
  note?: string
  criteria?: string[]
  answers?: Record<string, string>
}
