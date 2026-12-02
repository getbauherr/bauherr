import type { TicketRecord } from '../../../core/record/schema'
import type { AttachmentView } from '../../../core/views/attachments'
import { riskSentence } from './risk-sentence'

export type BriefPart = 'goal' | 'mockups' | 'flow' | 'criteria' | 'plan' | 'risk' | 'out' | 'shape'

export type AskOption = { id: string; label: string; detail: string }

export type AskModel = {
  id: string
  index: number
  total: number
  part: BriefPart
  partLabel: string
  why: string
  question: string
  recommended: string
  options: AskOption[]
}

export type BriefModel = {
  goal: string
  mockups: { id: number; caption: string; html: boolean }[]
  noMockup: boolean
  flow: string
  criteria: { id: string; text: string }[]
  plan: string[]
  risk: string
  outOfScope: string[]
  shape: string
  asks: AskModel[]
}

export type BriefSource = {
  record: TicketRecord
  mockups: AttachmentView[]
  noMockup: boolean
}

type Candidate = { part: BriefPart; label: string; text: string }

const wordsOf = (text: string): Set<string> =>
  new Set(text.toLowerCase().split(/[^a-z0-9]+/).filter((word) => word.length > 3))

export const detailOf = (preview: string | undefined): string => {
  if (!preview) return ''
  const first = preview.replace(/^(Yes|No): /, '').split(/(?:[:,.]\s|\s\()/)[0] ?? preview
  return first.replace(/\.$/, '')
}

const mockupsCandidate = (mockups: AttachmentView[]): Candidate[] =>
  mockups.length === 0 ? [] : [{ part: 'mockups', label: 'Mockups', text: mockups.map((m) => m.caption).join(' ') }]

const candidatesOf = ({ record, mockups }: BriefSource): Candidate[] => [
  ...mockupsCandidate(mockups),
  ...record.criteria.map((c) => ({ part: 'criteria' as const, label: `Criteria ${c.id.slice(1)}`, text: c.text })),
  ...record.plan.steps.map((step, i) => ({ part: 'plan' as const, label: `Plan, step ${i + 1}`, text: step })),
  { part: 'out', label: 'Out of scope', text: record.outOfScope.join(' ') },
  { part: 'goal', label: 'Goal', text: record.goal },
]

const GOAL: Candidate = { part: 'goal', label: 'Goal', text: '' }

const overlap = (a: Set<string>, text: string): number => [...wordsOf(text)].filter((word) => a.has(word)).length

export const aboutOf = (decision: TicketRecord['decisions'][number], candidates: Candidate[]): Candidate => {
  const asked = wordsOf([decision.question, ...decision.options.flatMap((o) => [o.label, o.preview ?? ''])].join(' '))
  let best = { candidate: candidates.at(-1) ?? GOAL, score: 0 }
  for (const candidate of candidates) {
    const score = overlap(asked, candidate.text)
    if (score > best.score) best = { candidate, score }
  }
  return best.candidate
}

const asksOf = (source: BriefSource): AskModel[] => {
  const open = source.record.decisions.filter((decision) => decision.answer === undefined)
  const candidates = candidatesOf(source)
  return open.map((decision, index) => {
    const about = aboutOf(decision, candidates)
    return {
      id: decision.id,
      index,
      total: open.length,
      part: about.part,
      partLabel: about.label,
      why: `Your answer settles ${about.label.toLowerCase()} of the Brief.`,
      question: decision.question,
      recommended: decision.recommended,
      options: decision.options.map((o) => ({ id: o.id, label: o.label, detail: detailOf(o.preview) })),
    }
  })
}

export const briefOf = (source: BriefSource): BriefModel => {
  const { record } = source
  return {
    goal: record.goal,
    mockups: source.mockups.map(({ id, caption, html }) => ({ id, caption, html })),
    noMockup: source.noMockup,
    flow: record.flow,
    criteria: record.criteria.map(({ id, text }) => ({ id, text })),
    plan: record.plan.steps,
    risk: riskSentence(record.risk),
    outOfScope: record.outOfScope,
    shape: record.shape,
    asks: asksOf(source),
  }
}
