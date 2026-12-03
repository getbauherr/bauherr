import type { NoSession } from '../../../core/views/rows'
import { duration } from './format'

export const API_KEY_PATH = '/settings/api-key'

const WORK: Record<string, string> = { builder: 'build', reviewer: 'review', verifier: 'check' }

export const noSessionSentence = (number: number, wait: NoSession, linked: boolean, now = Date.now()): string => {
  const queued = duration((now - Date.parse(wait.since)) / 1000)
  const where = linked ? `[Settings, Agent key](${API_KEY_PATH})` : 'Settings, Agent key'
  const work = WORK[wait.role] ?? 'work'
  const cause = `No ${wait.role} session is connected, so the ${work} of #${number} has not started`
  return `${cause} (queued ${queued}). Connect one: ${where}.`
}
