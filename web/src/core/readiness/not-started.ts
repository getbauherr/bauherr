export type NotStartedCause = 'conflict' | 'ci-down' | 'no-workflow'

export type NotStarted = {
  recordId: number
  number: number
  product: number
  since: string
  waitedMinutes: number
  cause: NotStartedCause
  text: string
}
