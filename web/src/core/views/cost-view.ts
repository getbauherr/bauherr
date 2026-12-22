export const COST_ROWS = ['intake', 'brief', 'build', 'review', 'verify'] as const

export type CostKey = (typeof COST_ROWS)[number]

export type TicketCost = { costUsd: number | null; measured: number; runs: number }

export type CostRow = { key: CostKey; runs: number; measured: number; costUsd: number; perTicket: number | null }

export type TopTicket = TicketCost & {
  recordId: number
  number: number
  title: string
  verifyRounds: number
  leadSeconds: number
}

export type CostSummary = {
  rows: CostRow[]
  total: { runs: number; measured: number; costUsd: number; medianPerTicket: number | null }
  tickets: { all: number; measured: number }
  top: TopTicket[]
}
