import type { TicketRecord } from '../../../core/record/schema'

export const riskSentence = (risk: TicketRecord['risk']): string => {
  if (risk === null) return 'Not assessed.'
  const door = risk.door === 'one-way' ? 'Cannot be undone.' : 'Can be undone.'
  const area = risk.areas.length > 0 ? ` Area: ${risk.areas.join(', ')}.` : ''
  return `${door}${area} Rollback: ${risk.rollback}`
}
