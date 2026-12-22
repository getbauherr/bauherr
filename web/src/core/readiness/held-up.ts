export type Held = { tickets: number; seconds: number }

export type HeldUp = { tickets: number; seconds: number; checks: Held; queued: Held }
