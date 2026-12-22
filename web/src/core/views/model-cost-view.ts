export type ModelCostRow = {
  key: string
  model: string
  provider: string
  connection: string | null
  runs: number
  requests: number
  failed: number
  failedShare: number | null
  cost: number | null
  unpriced: boolean
  unpricedRequests: number
  perAccepted: number | null
  series: number[]
  share: number | null
}

export type ModelCostView = {
  rows: ModelCostRow[]
  total: number
  accepted: number
  perAccepted: number | null
  requests: number
  unpricedRequests: number
  hasUnpriced: boolean
  failedShare: number | null
  top: { model: string; cost: number; share: number } | null
}
