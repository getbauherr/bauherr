import { type PriceChange } from './price-catalog'

export type PriceStatus = {
  fetchedAt: string
  attemptedAt: string
  source: string
  generatedAt: string | null
  models: number
  error: { at: string; message: string } | null
  changed?: PriceChange[]
  version: number
}
