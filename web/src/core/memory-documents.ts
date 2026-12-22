export const DOCUMENT_REASONS = ['edited', 'retro'] as const

export type DocumentReason = (typeof DOCUMENT_REASONS)[number]
