export type Position = { text: string; cut: boolean }

export type Positions = {
  rounds: number
  verifier: Position | null
  builder: Position | null
  handoffRunId: number | null
}
