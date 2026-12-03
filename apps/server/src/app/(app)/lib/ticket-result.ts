import type { Criterion } from '../../../core/record/schema'
import type { ScreenPair, TicketView } from '../../../core/views/ticket'
import type { ProofView } from '../../../core/views/ticket-parts'

export type ResultCriterion = {
  id: string
  text: string
  status: Criterion['status']
  verify: Criterion['verify']
  proofs: Pick<ProofView, 'id' | 'kind' | 'body' | 'url' | 'attachment'>[]
}

export type ResultModel = {
  summary: string
  criteria: ResultCriterion[]
  open: string[]
  asked: string | null
  pairs: ScreenPair[]
  changes: { text: string; tag: string }[]
  walkthrough: string[]
  notVerified: string[]
  factory: string[]
}

const SUMMARY_SENTENCES = 3

const MET = ['met', 'waived']

export const isMet = (status: Criterion['status']): boolean => MET.includes(status)

export const summaryOf = (handoff: string, goal: string): string => {
  const text = handoff.trim() === '' ? goal : handoff
  return text.split(/(?<=\.)\s/).slice(0, SUMMARY_SENTENCES).join(' ')
}

export const askedCriterion = (criteria: Criterion[], words: string): string | null =>
  criteria.find((criterion) => new RegExp(`\\b${criterion.id}\\b`, 'i').test(words))?.id ?? null

type Source = Pick<TicketView, 'record' | 'card' | 'proofs' | 'pairs'>

const factoryDecisions = (view: Source): string[] =>
  view.record.decisions
    .filter((decision) => decision.by === 'factory')
    .map((decision) => {
      const chosen = decision.options.find((option) => option.id === decision.answer)
      return `${decision.question} ${chosen?.label ?? ''}`.trim()
    })

export const resultModelOf = (view: Source, requested: string | undefined): ResultModel => {
  const { record } = view
  const asked = askedCriterion(record.criteria, view.card?.text ?? '')
  const proofs = new Map(view.proofs.map((group) => [group.criterion, group.proofs]))
  const criteria = record.criteria.map(({ id, text, status, verify }) => ({
    id,
    text,
    status,
    verify,
    proofs: (proofs.get(id) ?? []).map(({ id: proofId, kind, body, url, attachment }) => ({
      id: proofId,
      kind,
      body,
      url,
      attachment,
    })),
  }))
  const open = new Set([
    ...criteria.filter((criterion) => !isMet(criterion.status)).map((criterion) => criterion.id),
    ...[asked, requested].filter((id): id is string => id !== null && id !== undefined),
  ])
  const { result } = record
  return {
    summary: summaryOf(record.handoff, record.goal),
    criteria,
    open: criteria.filter((criterion) => open.has(criterion.id)).map((criterion) => criterion.id),
    asked,
    pairs: view.pairs,
    changes: result?.changes ?? [],
    walkthrough: result?.walkthrough ?? [],
    notVerified: result?.notVerified ?? [],
    factory: factoryDecisions(view),
  }
}
