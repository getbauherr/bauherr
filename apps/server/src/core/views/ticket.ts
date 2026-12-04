import { sql } from '@payloadcms/db-postgres'
import type { Payload } from 'payload'
import { z } from 'zod'
import { commitChecksUrl, STAGING_DEPLOYMENT, STAGING_VERSION } from '../deploy'
import { loadNotStarted, type NotStarted } from '../readiness/not-started'
import { productOfRecord } from '../readiness/tickets'
import { canArchive, canGoBack, fold } from '../lifecycle'
import { RecordNotFound } from '../record/errors'
import {
  readEvents,
  readRecord,
  type StoredCard,
  type StoredEvent,
  type StoredRecord,
  type WaitingOn,
} from '../record/store'
import type { TicketRecord } from '../record/schema'
import type { IntakeFacts } from '../intake/facts'
import { loadIntakeFacts } from '../intake/facts-store'
import { questionPostedAt } from '../intake/posted'
import { similarItems, type ItemHit } from '../mirror/search'
import { decisionOf, unmetAccepted, type DecisionView } from './decision'
import { positionsOf, type Positions } from './positions'
import { refinementOf, type RefinementView } from '../refine/view'
import { commentFilesOf, type CommentFile } from '../conversations/store'
import { commentsOf, type RequestComment } from '../requests/comments'
import { activityOf, type EventView } from './activity'
import { failuresOf, type FailureView } from './failures'
import { loadShots, pairsOf, type Pair } from '../attachments/pairs'
import { loadMockups, type AttachmentView } from './attachments'
import { costOf, type TicketCost } from './cost-view'
import { closedAsOf, endedOf, type ClosedAs, type NoSession } from './rows'
import { noSessionSql, STAGE_ENTRY, TERMINAL_EVENTS } from './sql'
import { statusOf, type TicketStatus } from './status'
import { steeringOf, type SteerView } from './steering'
import { loadTickets } from './time-load'
import type { TicketTime } from './time-split'
import {
  closedByAdoptedPull,
  loadChecks,
  loadItem,
  loadOtherPulls,
  loadProofs,
  loadRuns,
  pullNumberOf,
  type CheckView,
  type OtherPull,
  type ProofGroup,
  type RunView,
} from './ticket-parts'

export const SIMILAR_LIMIT = 3

export type { EventView }

export type PullView = {
  number: number
  title: string
  url: string
  state: string
  headSha: string
  author: string
  checks: CheckView[]
}

export type StagingView = { since: string; sha: string; url: string | null }

export type DeployView = { reason: 'failed' | 'overdue'; checks: string[]; url: string }

export type TicketView = {
  recordId: number
  number: number
  title: string
  status: TicketStatus
  noSession: NoSession | null
  closedAs: ClosedAs | null
  ended: 'accepted' | 'closed' | null
  facts: IntakeFacts | null
  version: number
  stage: StoredRecord['stage']
  waitingOn: WaitingOn
  parked: string | null
  card: StoredCard | null
  decision: DecisionView | null
  acceptedUnmet: string[]
  record: TicketRecord
  source: { repo: string; number: number; title: string; body: string; url: string } | null
  fromReadiness: number | null
  checksNotStarted: NotStarted | null
  events: EventView[]
  runs: RunView[]
  failures: FailureView[]
  proofs: ProofGroup[]
  mockups: AttachmentView[]
  refinement: RefinementView
  commentFiles: CommentFile[]
  comments: RequestComment[]
  steering: SteerView[]
  noMockup: boolean
  pairs: ScreenPair[]
  pullRequest: PullView | null
  verifySince: string | null
  similarItems: ItemHit[]
  adopted: { pr: number; author: string } | null
  otherPulls: OtherPull[]
  deploy: DeployView | null
  staging: StagingView | null
  deployUnconfirmed: boolean
  positions: Positions | null
  canGoBack: boolean
  canArchive: boolean
  archived: boolean
  restorable: boolean
  timing: { time: TicketTime; cost: TicketCost }
}

export type ScreenPair = Pair & { mockup: AttachmentView }

export type TicketFilter = { workspace: number; recordId: number }

const pullOf = async (
  payload: Payload,
  workspace: number,
  repo: string,
  number: number | undefined,
): Promise<PullView | null> => {
  if (number === undefined) return null
  const item = await loadItem(payload, { workspace, repo, number })
  if (!item) return null
  const { title, url, state, headSha, author } = item
  return { number, title, url, state, headSha, author, checks: await loadChecks(payload, item) }
}

const pullsOf = async (payload: Payload, stored: StoredRecord, events: StoredEvent[]) => {
  const { repo, number, adopted } = stored.record.source
  const pr = pullNumberOf(stored, events)
  const pullRequest = await pullOf(payload, stored.workspace, repo, pr)
  return {
    pullRequest,
    adopted: adopted === undefined ? null : { pr: adopted.pr, author: pullRequest?.author ?? '' },
    otherPulls: await loadOtherPulls(payload, { workspace: stored.workspace, repo, issue: number, except: pr }),
  }
}

const deployOf = (stored: StoredRecord, events: StoredEvent[], pull: PullView | null): DeployView | null => {
  const stalled = events.findLast((event) => event.type === 'ship.deploy-stalled')
  const merged = events.findLast((event) => event.type === 'ship.merged')
  if (stored.card?.reason !== 'deploy-stalled' || stalled?.type !== 'ship.deploy-stalled') return null
  if (merged?.type !== 'ship.merged' || pull === null) return null
  const { reason, checks } = stalled.data
  return { reason, checks, url: commitChecksUrl(stored.record.source.forge, pull.url, merged.data.sha) }
}

const noSessionRow = z.object({ role: z.string(), since: z.coerce.date() })

const stagingRow = z.object({ name: z.string(), conclusion: z.string().nullable(), url: z.string().nullable() })

type Confirmed = { url: string | null }

const stagingConfirmed = async (payload: Payload, pull: number, sha: string): Promise<Confirmed | null> => {
  const result = await payload.db.drizzle.execute(sql`
    SELECT "name", "conclusion", "url" FROM "mirror_checks"
    WHERE "item_id" = ${pull} AND "sha" = ${sha} AND "name" IN (${STAGING_DEPLOYMENT}, ${STAGING_VERSION})`)
  const rows = result.rows.map((row) => stagingRow.parse(row))
  const passed = (name: string) => rows.find((row) => row.name === name && row.conclusion === 'success')
  const deployment = passed(STAGING_DEPLOYMENT)
  if (!deployment || !passed(STAGING_VERSION)) return null
  return { url: deployment.url && /^https?:\/\//.test(deployment.url) ? deployment.url : null }
}

const stagingOf = async (
  payload: Payload,
  stored: StoredRecord,
  events: StoredEvent[],
  pull: PullView | null,
): Promise<{ staging: StagingView | null; deployUnconfirmed: boolean }> => {
  const merged = events.findLastIndex((event) => event.type === 'ship.merged')
  const deployed = events.findLast((event, index) => index > merged && event.type === 'ship.deployed')
  const mergeEvent = events[merged]
  if (mergeEvent?.type !== 'ship.merged' || !deployed || pull === null) {
    return { staging: null, deployUnconfirmed: false }
  }
  const where = { workspace: stored.workspace, repo: stored.record.source.repo, number: pull.number }
  const item = await loadItem(payload, where)
  const sha = mergeEvent.data.sha
  const confirmed = item ? await stagingConfirmed(payload, item.id, sha) : null
  if (!confirmed) return { staging: null, deployUnconfirmed: true }
  return { staging: { since: deployed.createdAt, sha, url: confirmed.url }, deployUnconfirmed: false }
}

const verifySinceOf = (events: StoredEvent[]): string | null =>
  events.findLast((event) => STAGE_ENTRY[event.type] === 'verify')?.createdAt ?? null

const NOT_ENDED = { ended: null, closedAs: null } as const

const reasonOf = (event: StoredEvent | undefined): string | null =>
  event && 'reason' in event.data ? event.data.reason : null

const endOf = (stored: StoredRecord, events: StoredEvent[]) => {
  if (stored.waitingOn !== 'nobody' || stored.parked !== null) return NOT_ENDED
  const last = events.findLast((event) => TERMINAL_EVENTS.includes(event.type))
  const type = last?.type ?? null
  const ended = endedOf(type) ?? 'closed'
  return { ended, closedAs: ended === 'closed' ? closedAsOf(type, reasonOf(last)) : null }
}

type Ended = 'accepted' | 'closed' | null

const noSessionOf = async (payload: Payload, recordId: number): Promise<NoSession | null> => {
  const found = await payload.db.drizzle.execute(sql`
    SELECT s."role", s."created_at" AS since FROM "stage_runs" s
    JOIN "records" r ON r."id" = s."record_id" JOIN "products" p ON p."id" = r."product_id"
    WHERE s."record_id" = ${recordId} AND s."status" = 'queued' AND ${noSessionSql(new Date())}
    ORDER BY s."id" LIMIT 1`)
  const [row] = found.rows.map((raw) => noSessionRow.parse(raw))
  return row ? { role: row.role, since: row.since.toISOString() } : null
}

const statusFor = (
  stored: StoredRecord,
  runs: RunView[],
  events: StoredEvent[],
  ended: Ended,
  noSession: NoSession | null,
): TicketStatus => {
  const live = runs.find((run) => run.status === 'queued' || run.status === 'claimed')
  const { stage, waitingOn, card, parked } = stored
  const claimed = live?.status === 'claimed'
  const questionDrafted = questionPostedAt(events) === null
  const reviewer = live?.role === 'reviewer'
  const hasRun = live !== undefined
  const input = { stage, waitingOn, card, parked, hasRun, reviewer, claimed, questionDrafted, ended }
  return statusOf({ ...input, noSession: noSession !== null })
}

const lacksMockup = (record: TicketRecord, mockups: AttachmentView[]): boolean =>
  record.visible && mockups.length === 0

const pairsFor = async (payload: Payload, record: TicketRecord, recordId: number, mockups: AttachmentView[]) => {
  if (!record.visible) return []
  const screens = mockups.map((mockup) => mockup.screen)
  return pairsOf(screens, await loadShots(payload, recordId)).flatMap((pair) => {
    const mockup = mockups.find((candidate) => candidate.screen === pair.screen)
    return mockup ? [{ ...pair, mockup }] : []
  })
}

const originOf = async (payload: Payload, stored: StoredRecord) => {
  const { workspace, id, record } = stored
  const [notStarted] = await loadNotStarted(payload, { workspace, recordId: id, now: new Date() })
  return {
    fromReadiness: record.source.readiness === undefined ? null : await productOfRecord(payload, id),
    checksNotStarted: notStarted ?? null,
  }
}

const timingOf = async (payload: Payload, recordId: number): Promise<TicketView['timing']> => {
  const [data] = await loadTickets(payload, [recordId], new Date())
  if (!data) throw new RecordNotFound(`Record ${recordId} does not exist: check the id.`)
  return { time: data.time, cost: costOf(data.runs) }
}

const archiveOf = async (payload: Payload, stored: StoredRecord, folded: ReturnType<typeof fold>) => ({
  canGoBack: canGoBack(folded),
  canArchive: canArchive(folded),
  archived: folded.closed === 'archived',
  restorable:
    folded.closed === 'archived' ||
    (folded.closed === 'closed-on-forge' && !(await closedByAdoptedPull(payload, stored))),
})

export const ticket = async (payload: Payload, filter: TicketFilter): Promise<TicketView> => {
  const stored = await readRecord(payload, filter.recordId)
  if (stored.workspace !== filter.workspace) {
    throw new RecordNotFound(`Record ${filter.recordId} does not exist: check the id.`)
  }
  const { repo, number } = stored.record.source
  const events = await readEvents(payload, stored.id)
  const issue = await loadItem(payload, { workspace: stored.workspace, repo, number })
  const runs = await loadRuns(payload, stored.id)
  const { ended, closedAs } = endOf(stored, events)
  const waiting = await noSessionOf(payload, stored.id)
  const status = statusFor(stored, runs, events, ended, waiting)
  const folded = fold(events)
  const pulls = await pullsOf(payload, stored, events)
  const mockups = await loadMockups(payload, stored.id)
  const comments = await commentsOf(payload, stored.id, events)
  return {
    recordId: stored.id,
    number,
    title: issue?.title ?? `#${number}`,
    status,
    noSession: status === 'waiting-for-session' ? waiting : null,
    closedAs,
    ended,
    facts: stored.stage === 'intake' ? await loadIntakeFacts(payload, stored) : null,
    version: stored.version,
    stage: ended ? 'done' : stored.stage,
    waitingOn: stored.waitingOn,
    parked: stored.parked,
    card: stored.card,
    decision: decisionOf(stored.card, stored.record, folded),
    acceptedUnmet: unmetAccepted(stored.record, folded),
    record: stored.record,
    ...(await originOf(payload, stored)),
    source: issue && { repo, number, title: issue.title, body: issue.body, url: issue.url },
    events: activityOf(events),
    runs,
    failures: failuresOf(events, folded.failedRuns),
    proofs: await loadProofs(payload, stored.id),
    mockups,
    refinement: refinementOf(events),
    commentFiles: await commentFilesOf(payload, stored.id),
    comments,
    steering: steeringOf(comments, events),
    noMockup: lacksMockup(stored.record, mockups),
    pairs: await pairsFor(payload, stored.record, stored.id, mockups),
    ...pulls,
    verifySince: verifySinceOf(events),
    deploy: deployOf(stored, events, pulls.pullRequest),
    ...(await stagingOf(payload, stored, events, pulls.pullRequest)),
    positions: positionsOf({ card: stored.card, record: stored.record, runs, events }),
    ...(await archiveOf(payload, stored, folded)),
    timing: await timingOf(payload, stored.id),
    similarItems: issue ? await similarItems(payload, issue.id, SIMILAR_LIMIT, 'issue') : [],
  }
}
