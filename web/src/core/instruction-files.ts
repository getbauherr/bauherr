import type { Reach } from '@/api/generated/Reach'
import type { Warning } from '@/api/generated/Warning'

export type { Reach, Warning }

export const REACH_LABEL: Record<Reach, string> = {
  handed: 'Handed by the factory',
  session: "Loaded by the agent's own session",
  'not-loaded': 'Not loaded',
}

export const WARNING_LABEL: Record<Warning, string> = {
  long: 'Over 200 lines',
  cut: 'Cut off before the agent sees it',
}
