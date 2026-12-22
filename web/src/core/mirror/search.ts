export type ItemHit = {
  id: number
  repo: string
  number: number
  kind: 'issue' | 'pr'
  title: string
  state: 'open' | 'closed' | 'merged'
  url: string
  rank: number
}
