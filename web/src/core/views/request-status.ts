import type { TicketRow } from '@/api/types/views'
import { statusOf, type TicketStatus } from './status'
export type { RequestBucket } from '@/api/generated/RequestBucket'
import type { RequestMark } from '@/api/generated/RequestMark'
import type { RequestTone } from '@/api/generated/RequestTone'
import type { RequestStatus } from '@/api/generated/RequestStatus'
export type { RequestFilter } from '@/api/generated/RequestFilter'
import type { RequestListRow } from '@/api/generated/RequestListRow'

export type { RequestMark, RequestTone, RequestStatus, RequestListRow }

export const REQUEST_BUCKETS = ['open', 'live', 'closed'] as const

type Input = Pick<
  TicketRow,
  'stage' | 'waitingOn' | 'card' | 'parked' | 'ended' | 'closedAs' | 'run' | 'questionDrafted'
>

const CLOSE_REASONS: Record<string, string> = {
  'not-a-bug': 'not a bug',
  duplicate: 'duplicate',
  'not-planned': 'not planned',
  discarded: 'discarded',
  'closed-on-forge': 'closed in the issue tracker',
  archived: 'archived',
  answered: 'answered',
}

const open = (word: string, tone: RequestTone, mark: RequestMark): RequestStatus => ({
  word,
  tone,
  mark,
  bucket: 'open',
})

const OPEN_STATUS: Partial<Record<TicketStatus, RequestStatus>> = {
  'brief-needs-approval': open('Plan waiting for approval', 'neutral', '·'),
  'result-ready': open('Ready to try', 'ok', '✓'),
  triaging: open('Received', 'neutral', '·'),
  'question-drafted': open('Received', 'neutral', '·'),
}

const closedStatus = (row: Input): RequestStatus => {
  const reason = row.closedAs === null ? undefined : CLOSE_REASONS[row.closedAs]
  return { word: reason ? `Closed: ${reason}` : 'Closed', tone: 'neutral', mark: '×', bucket: 'closed' }
}

const openStatus = (row: Input, mine: boolean): RequestStatus => {
  const status = statusOf({
    ...row,
    hasRun: row.run !== null,
    reviewer: row.run?.role === 'reviewer',
    claimed: row.run?.leasedBy != null,
    noSession: false,
  })
  if (status === 'queued' && row.stage === 'intake') return open('Received', 'neutral', '·')
  if (status === 'reporter-asked') return open(mine ? 'Waiting for you' : 'Waiting for the requester', 'warn', '!')
  return OPEN_STATUS[status] ?? open('In progress', 'accent', '◐')
}

export const requestStatus = (row: Input, mine: boolean): RequestStatus => {
  if (row.ended === 'accepted') return { word: 'Live', tone: 'ok', mark: '✓', bucket: 'live' }
  if (row.ended === 'closed') return closedStatus(row)
  return openStatus(row, mine)
}

export const REQUEST_FILTERS = [...REQUEST_BUCKETS, 'mine'] as const

export type Viewer = { forgeLogins: string[]; sentRecordIds: number[] }

export const listRequests = (rows: TicketRow[], viewer: Viewer): RequestListRow[] =>
  rows
    .map((row) => {
      const mine =
        viewer.forgeLogins.includes(row.reporter.toLowerCase()) || viewer.sentRecordIds.includes(row.recordId)
      return { row, status: requestStatus(row, mine), mine }
    })
    .sort((a, b) => +b.row.changedAt - +a.row.changedAt)
