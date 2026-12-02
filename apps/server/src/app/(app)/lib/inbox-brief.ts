import type { TicketRecord } from '../../../core/record/schema'
import type { AttachmentView } from '../../../core/views/attachments'
import { displayRef, refLabel } from '../../../core/refine/refs'
import type { PinView, RefinementView } from '../../../core/refine/view'
import { riskSentence } from './risk-sentence'

export type BriefPart = 'goal' | 'mockups' | 'flow' | 'criteria' | 'plan' | 'risk' | 'out' | 'shape'

export type AskOption = { id: string; label: string; detail: string }

export type AskModel = {
  id: string
  index: number
  total: number
  ref: string
  refLabel: string
  topics: string[] | null
  why: string
  question: string
  recommended: string
  options: AskOption[]
}

export type LineMark = { kind: 'changed' | 'added' | 'removed'; old?: string }

export type RemovedLine = { part: 'criteria' | 'plan' | 'out'; id: string; text: string; label: string }

export type BriefModel = {
  goal: string
  mockups: { id: number; caption: string; html: boolean }[]
  pins: PinView[]
  pinnable: boolean
  noMockup: boolean
  flow: string
  criteria: { id: string; text: string }[]
  plan: { ref: string; text: string }[]
  risk: string
  outOfScope: string[]
  shape: string
  marks: Record<string, LineMark>
  removed: RemovedLine[]
  decided: { id: string; text: string }[]
  asks: AskModel[]
}

export type BriefSource = {
  record: TicketRecord
  mockups: AttachmentView[]
  noMockup: boolean
  refinement: RefinementView
}

type Candidate = { ref: string; label: string; text: string }

const wordsOf = (text: string): Set<string> =>
  new Set(text.toLowerCase().split(/[^a-z0-9]+/).filter((word) => word.length > 3))

export const detailOf = (preview: string | undefined): string => {
  if (!preview) return ''
  const first = preview.replace(/^(Yes|No): /, '').split(/(?:[:,.]\s|\s\()/)[0] ?? preview
  return first.replace(/\.$/, '')
}

const mockupsCandidate = (mockups: AttachmentView[]): Candidate[] =>
  mockups.length === 0
    ? []
    : [{ ref: 'mockups', label: refLabel('mockups'), text: mockups.map((m) => m.caption).join(' ') }]

const candidatesOf = ({ record, mockups }: Pick<BriefSource, 'record' | 'mockups'>): Candidate[] => [
  ...mockupsCandidate(mockups),
  ...record.criteria.map((c) => ({ ref: c.id, label: refLabel(c.id), text: c.text })),
  ...record.plan.steps.map((step, i) => ({ ref: `step${i + 1}`, label: refLabel(`step${i + 1}`), text: step })),
  { ref: 'out', label: refLabel('out'), text: record.outOfScope.join(' ') },
  { ref: 'goal', label: refLabel('goal'), text: record.goal },
]

const GOAL: Candidate = { ref: 'goal', label: refLabel('goal'), text: '' }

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
  const done = decidedOf(source.record).length
  const candidates = candidatesOf(source)
  return open.map((decision, position) => {
    const about = decision.part === undefined ? aboutOf(decision, candidates) : null
    const ref = decision.part ?? about?.ref ?? 'goal'
    return {
      id: decision.id,
      index: done + position,
      total: done + open.length,
      ref,
      refLabel: refLabel(ref),
      topics: source.refinement.topics,
      why: decision.why ?? `Your answer settles ${refLabel(ref).toLowerCase()} of the Brief.`,
      question: decision.question,
      recommended: decision.recommended,
      options: decision.options.map((o) => ({ id: o.id, label: o.label, detail: detailOf(o.preview) })),
    }
  })
}

const decidedOf = (record: TicketRecord) =>
  record.decisions
    .filter((decision) => decision.answer !== undefined && decision.by === 'owner')
    .map((decision) => ({
      id: decision.id,
      text:
        decision.text ??
        decision.options.find((option) => option.id === decision.answer)?.label ??
        decision.answer ??
        '',
    }))

const marksOf = ({ marks }: RefinementView): Pick<BriefModel, 'marks' | 'removed'> => ({
  marks: Object.fromEntries(
    marks
      .filter((entry) => entry.kind !== 'removed')
      .map((entry) => [entry.ref, { kind: entry.kind, ...(entry.old === undefined ? {} : { old: entry.old }) }]),
  ),
  removed: marks
    .filter((entry) => entry.kind === 'removed' && entry.part !== 'goal')
    .map((entry) => ({
      part: entry.part as RemovedLine['part'],
      id: entry.ref,
      text: entry.old ?? '',
      label: `Removed: ${refLabel(displayRef(entry.part, entry.ref))}`,
    })),
})

export const briefOf = (source: BriefSource): BriefModel => {
  const { record } = source
  return {
    goal: record.goal,
    mockups: source.mockups.map(({ id, caption, html }) => ({ id, caption, html })),
    pins: source.refinement.pins,
    pinnable: false,
    noMockup: source.noMockup,
    flow: record.flow,
    criteria: record.criteria.map(({ id, text }) => ({ id, text })),
    plan: record.plan.steps.map((text, index) => ({ ref: `step${index + 1}`, text })),
    risk: riskSentence(record.risk),
    outOfScope: record.outOfScope,
    shape: record.shape,
    ...marksOf(source.refinement),
    decided: decidedOf(record),
    asks: asksOf(source),
  }
}
