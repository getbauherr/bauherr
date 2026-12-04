import { isMerge, plainReason } from '../../../core/views/failures'
import type { TicketView } from '../../../core/views/ticket'

export type FactSource = Pick<TicketView, 'failures' | 'runs' | 'events' | 'facts' | 'deploy'>

const times = (n: number, noun: string): string => `${n} ${noun}${n === 1 ? '' : 's'}`

const failedRuns = (view: FactSource): string[] => {
  const merges = view.failures.filter(isMerge)
  const runs = view.failures.filter((failure) => !isMerge(failure))
  const lines = [
    ...(merges.length > 0 ? [`The merge failed ${times(merges.length, 'time')}.`, plainReason(merges.at(-1)!)] : []),
    ...(runs.length > 0 ? [`${times(runs.length, 'run')} failed.`, `Last error: ${plainReason(runs.at(-1)!)}`] : []),
  ]
  if (lines.length > 0) return lines
  const failed = view.runs.filter((run) => run.status === 'failed' || run.status === 'expired')
  return failed.length === 0 ? [] : [`${times(failed.length, 'run')} failed.`]
}

const reporterSilent = (view: FactSource): string[] => {
  const asked = view.events.filter((event) => event.type === 'intake.asked').length
  return [`The reporter was asked in ${times(asked, 'round')} and did not reply.`]
}

const disputed = (view: FactSource): string[] =>
  view.facts && view.facts.missing.length > 0 ? [`Missing from the issue: ${view.facts.missing.join(', ')}.`] : []

const deployStalled = (view: FactSource): string[] => {
  if (!view.deploy) return []
  const names = view.deploy.checks.join(', ')
  return view.deploy.reason === 'failed'
    ? [`These deploy checks failed: ${names}.`]
    : [`No result arrived in the time you set for: ${names}.`]
}

export const recommendedOption = (view: Pick<TicketView, 'deploy'>, reason: string): string | null =>
  reason === 'deploy-stalled' && view.deploy?.reason === 'failed' ? 'check-again' : null

const FACTS: Record<string, (view: FactSource) => string[]> = {
  'failed-runs': failedRuns,
  'reporter-silent': reporterSilent,
  disputed,
  'deploy-stalled': deployStalled,
}

export const questionFacts = (view: FactSource, reason: string): string[] => FACTS[reason]?.(view) ?? []
