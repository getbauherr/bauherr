export type SessionState = 'working' | 'idle' | 'silent' | 'closed'

export type SessionRow = {
  id: number
  role: string
  label: string | null
  keyLabel: string
  connectedAt: string
  lastSeenAt: string
  state: SessionState
  capacity: number
  tickets: SessionTicket[]
}

export type SessionTicket = { recordId: number; number: number }
