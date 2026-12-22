import { type CostSummary } from './cost-view'
import { type TimeSummary } from './insights'
import { type ModelCostView } from './model-cost-view'
import { type Totals } from './totals'

export const RANGES = [7, 30, 90] as const

export type Range = (typeof RANGES)[number]

export type InsightsView = {
  days: Range
  product: number | null
  products: { id: number; name: string }[]
  time: TimeSummary
  cost: CostSummary
  outside: number | null
  models: ModelCostView
  autoAccepted: { total: number; sentBack: number }
  totals: Totals
}
