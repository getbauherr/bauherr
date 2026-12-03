import type { NoSession } from '../../../core/views/rows'
import { duration } from './format'

const WORK: Record<string, string> = { builder: 'build', reviewer: 'review', verifier: 'check' }

export const noSessionSentence = (number: number, wait: NoSession, now = Date.now()): string => {
  const queued = duration((now - Date.parse(wait.since)) / 1000)
  const work = WORK[wait.role] ?? 'work'
  return `No ${wait.role} session is connected, so the ${work} of #${number} has not started (queued ${queued}).`
}
