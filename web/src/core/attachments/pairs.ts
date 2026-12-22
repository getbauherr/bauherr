export type Shot = { id: number; kind: 'before' | 'after'; screen: string; width: number; sha: string }

export type Pair = { screen: string; width: number; before: Shot | null; after: Shot | null }
