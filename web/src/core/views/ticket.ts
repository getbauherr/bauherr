import { type NotStarted } from '../readiness/not-started'
import { type StoredCard, type StoredRecord, type WaitingOn } from '../record/store'
import type { TicketRecord } from '../record/schema'
import type { IntakeFacts } from '../intake/facts'
import { type ItemHit } from '../mirror/search'
import { type DecisionView } from './decision'
import { type Positions } from './positions'
import { type RefinementView } from '../refine/view'
import { type CommentFile } from '../conversations/store'
import { type RequestComment } from '../requests/comments'
import { type EventView } from './activity'
import { type FailureView } from './failures'
import { type Pair } from '../attachments/pairs'
import { type AttachmentView } from './attachments'
import { type TicketCost } from './cost-view'
import { type ClosedAs, type NoSession } from './rows'
import { type TicketStatus } from './status'
import { type SteerView } from './steering'
import type { TicketTime } from './time-split'
import { type CheckView, type OtherPull, type ProofGroup, type RunView } from './ticket-parts'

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
