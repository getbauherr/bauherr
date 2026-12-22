import type { Stage } from '../events'

export type FailureView = { stage: Stage; runId: string; reason: string }

const MERGE_RUN = 'merge'

const FORGE_ERROR = /^(GitHub|GitLab) [A-Z]+ \S+ -> \d+: ([\s\S]*)$/

export const isMerge = (failure: FailureView): boolean => failure.runId === MERGE_RUN

const messageOf = (body: string): string | null => {
  const quoted = /"message"\s*:\s*"((?:[^"\\]|\\.)*)"/.exec(body)?.[1]
  if (quoted === undefined) return null
  try {
    return JSON.parse(`"${quoted}"`) as string
  } catch {
    return quoted
  }
}

export const forgeOf = (failure: FailureView): string | null => FORGE_ERROR.exec(failure.reason)?.[1] ?? null

export const plainReason = (failure: FailureView): string => {
  const match = FORGE_ERROR.exec(failure.reason)
  const message = match ? messageOf(match[2] ?? '') : null
  const text = message ?? failure.reason
  const clean = text.replace(/\s*https?:\/\/\S+/g, '').trim()
  const sentence = /[.!?]$/.test(clean) ? clean : `${clean}.`
  return match ? `${match[1]} said: "${sentence}"` : sentence
}

const times = (n: number): string => (n === 1 ? 'once' : n === 2 ? 'twice' : `${n} times`)

export const failureSummary = (failures: FailureView[]): string | null => {
  const merges = failures.filter(isMerge)
  if (merges[0] && merges.length === failures.length) {
    const forge = forgeOf(merges[0])
    const where = forge ? ` on ${forge}` : ''
    return `The merge${where} failed ${times(merges.length)} in a row. What should the factory do?`
  }
  return null
}
