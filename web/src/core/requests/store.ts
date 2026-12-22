export type DraftState = 'open' | 'sent' | 'joined' | 'closed'

export type DraftFile = { id: number; name: string; contentType: string; bytes: number }
