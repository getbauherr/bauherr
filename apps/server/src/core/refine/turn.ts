import type { Payload } from 'payload'
import { inLockedRecord } from '../conn'
import type { RefineFrom } from '../events'
import { InvalidPatch, VersionConflict } from '../record/errors'
import type { Decision, RecordField, TicketRecord } from '../record/schema'
import { appendEvent, patchRecord, readEvents, readRecord, type StoredRecord } from '../record/store'
import { ModelNotConnected, type RetroModel } from '../retro/model'
import { MAX_DECISIONS, messageOf, systemOf } from './context'
import { addMockupVersion, latestHtmlMockup, type HtmlMockup } from './mockup'
import { parseRefine, type NextQuestion, type RefineOutput } from './output'
import { applyBriefPatch, changesOf, PatchRefused, refsOf, type BriefPatch, type Mark } from './patch'
import { refinementOf } from './view'

const OPTION_IDS = ['a', 'b', 'c', 'd']

export type RefineDeps = { model: RetroModel; writesMockups: (workspace: number) => Promise<boolean> }
export type RefineInput = { workspace: number; recordId: number; from: RefineFrom }
export type RefineOutcome =
  | { kind: 'refined'; status: RefineOutput['status']; note: string }
  | { kind: 'failed'; reason: string }

const withoutMockup = (patch: BriefPatch): BriefPatch => {
  const rest = { ...patch }
  delete rest.mockup
  return rest
}

const questionOf = (decisions: Decision[], next: NextQuestion): Decision => ({
  id: `d${Math.max(0, ...decisions.map((decision) => Number(decision.id.slice(1)))) + 1}`,
  question: next.question,
  options: next.options.map((option, index) => ({
    id: OPTION_IDS[index] ?? `o${index}`,
    label: option.label,
    ...(option.detail === undefined ? {} : { preview: option.detail }),
  })),
  recommended: OPTION_IDS[next.recommended - 1] ?? 'a',
  part: next.ref,
  why: next.why,
})

const hasOpen = (decisions: Decision[]): boolean => decisions.some((decision) => decision.answer === undefined)

type Settled = { status: RefineOutput['status']; decisions: Decision[]; asked: string | undefined }

const settle = (decisions: Decision[], out: RefineOutput): Settled => {
  if (out.status !== 'ask') return { status: out.status, decisions, asked: undefined }
  if (hasOpen(decisions)) return { status: 'ask', decisions, asked: undefined }
  if (decisions.length >= MAX_DECISIONS || out.next === undefined) {
    return { status: 'done', decisions, asked: undefined }
  }
  const question = questionOf(decisions, out.next)
  return { status: 'ask', decisions: [...decisions, question], asked: question.id }
}

const failed = async (
  payload: Payload,
  input: RefineInput,
  reason: string,
  unreachable = false,
): Promise<RefineOutcome> => {
  const text = reason.trim() === '' ? 'unknown error' : reason.slice(0, 300)
  const data = { from: input.from, reason: text, ...(unreachable ? { unreachable } : {}) }
  await appendEvent(payload, input.recordId, { type: 'brief.refine-failed', data, actor: 'factory' })
  return { kind: 'failed', reason: text }
}

type Prepared = { stored: StoredRecord; mockup: HtmlMockup | null; canMockup: boolean; system: string }

const prepare = async (payload: Payload, deps: RefineDeps, input: RefineInput): Promise<Prepared> => {
  const stored = await readRecord(payload, input.recordId)
  const mockup = await latestHtmlMockup(payload, input.recordId)
  const canMockup = mockup !== null && (await deps.writesMockups(input.workspace))
  const turns = refinementOf(await readEvents(payload, input.recordId)).turns
  const context = {
    record: stored.record,
    turns,
    mockupHtml: mockup?.html ?? null,
    canMockup,
    number: stored.record.source.number,
  }
  return { stored, mockup, canMockup, system: systemOf(context) }
}

const refsFor = (from: RefineFrom, out: RefineOutput, marks: Mark[]): string[] =>
  [...new Set([...(from.pin ? [`pin${from.pin.n}`] : []), ...out.refs, ...refsOf(marks)])].slice(0, 6)

const fieldsOf = (record: TicketRecord, applied: Partial<TicketRecord>, settled: Settled): Partial<TicketRecord> => ({
  ...applied,
  ...(settled.decisions === record.decisions ? {} : { decisions: settled.decisions }),
})

const persist = (payload: Payload, input: RefineInput, prepared: Prepared, out: RefineOutput) =>
  inLockedRecord(payload, input.recordId, async (tx) => {
    const current = await readRecord(tx, input.recordId)
    if (current.version !== prepared.stored.version) {
      throw new VersionConflict(`Record ${input.recordId} changed while the factory thought: try again.`)
    }
    const applied = applyBriefPatch(current.record, prepared.canMockup ? out.patch : withoutMockup(out.patch))
    const settled = settle(current.record.decisions, out)
    const html = prepared.mockup === null ? null : applied.mockup
    const base = prepared.mockup
    const mockup = html === null || base === null ? undefined : await addMockupVersion(tx, input.recordId, base, html)
    const fields = fieldsOf(current.record, applied.fields, settled)
    const writes = Object.keys(fields) as RecordField[]
    if (writes.length > 0) {
      const by = { stage: 'brief', runId: 'owner' } as const
      await patchRecord(tx, input.recordId, { expectedVersion: current.version, writes, patch: fields, by })
    }
    const data = {
      from: input.from,
      reply: out.reply,
      status: settled.status,
      topics: settled.status === 'done' ? [] : out.topics,
      refs: refsFor(input.from, out, applied.marks),
      marks: applied.marks,
      changes: changesOf(applied.marks),
      ...(settled.asked === undefined ? {} : { asked: settled.asked }),
      ...(mockup === undefined ? {} : { mockup }),
    }
    await appendEvent(tx, input.recordId, { type: 'brief.refined', data, actor: 'factory' })
    return settled.status
  })

const REFUSED = [PatchRefused, InvalidPatch, VersionConflict]

export const refineTurn = async (payload: Payload, deps: RefineDeps, input: RefineInput): Promise<RefineOutcome> => {
  const prepared = await prepare(payload, deps, input)
  let out: RefineOutput
  try {
    const raw = await deps.model(input.workspace, prepared.system, [{ role: 'user', content: messageOf(input.from) }])
    out = parseRefine(raw)
  } catch (error) {
    const reason = error instanceof Error ? error.message : 'The model did not answer.'
    return failed(payload, input, reason, error instanceof ModelNotConnected)
  }
  try {
    const status = await persist(payload, input, prepared, out)
    return { kind: 'refined', status, note: out.reply }
  } catch (error) {
    if (REFUSED.some((refused) => error instanceof refused)) return failed(payload, input, (error as Error).message)
    throw error
  }
}
