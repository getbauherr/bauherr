import type { AlertState } from '@/core/alerts/store'
import type { ConversationMessage } from '@/core/conversations/store'
import type { Stage } from '@/core/events'
import type { ForgeLimits } from '@/core/forge/limits'
import type { DocumentReason } from '@/core/memory-documents'
import type { ReadinessView } from '@/core/readiness/view'
import type { DiffLine, DriftLine } from '@/core/record/diff'
import type { ReleasePanel } from '@/core/releases/panel'
import type { ReleasesView } from '@/core/releases/view'
import type { DraftView } from '@/core/requests/view'
import type { Opening, Outcome, Proposal, RetroState } from '@/core/retro/schema'
import type { Retro } from '@/core/retro/store'
import type { Board, BoardCard } from '@/core/views/board'
import type { Capacity } from '@/core/views/capacity'
import type { FirstLook } from '@/core/views/first-look'
import type { Hold, NoAgentHold } from '@/core/views/holds'
import type { InboxChunk, InboxCursor } from '@/core/views/inbox'
import type { InsightsView } from '@/core/views/insights-page'
import type { InstructionFilesView } from '@/core/views/instruction-files'
import type { LaneCursor } from '@/core/views/lanes'
import type { MemoryProduct } from '@/core/views/memory-products'
import type { ProductSettings } from '@/core/views/product-settings'
import type { TicketRefs } from '@/core/views/refs'
import type { RequestCursor } from '@/core/views/request-list'
import type { RequestFilter, RequestListRow } from '@/core/views/request-status'
import type { FeedItem } from '@/core/views/run-feed'
import type { SessionRow } from '@/core/views/sessions'
import type { Stats } from '@/core/views/stats'
import type { TicketView } from '@/core/views/ticket'
import type { TicketRelations } from '@/core/views/ticket-relations'
import type { Role } from '@/lib/people'
import type { PriceStatus } from '@/lib/prices'
import type { DocumentChoice } from './requests'

export type LoginConfig = { signedIn: boolean; oidc: boolean; oidcName: string | null }

export type WorkspaceRef = { id: number; slug: string; name: string }

export type Me = {
  id: number
  email: string
  role: Role
  admin: boolean
  productOwner: boolean
  githubLogin: string | null
  workspaces: WorkspaceRef[]
  current: WorkspaceRef | null
  waitingOnYou: number
  holds: NoAgentHold[] | null
  version: string
  publicUrl: string
}

export type ProductRef = { id: number; name: string }

export type SomedayLine = { product: number; repo: string; count: number; href: string }

export type ForgeHold = { message: string; until: string }

export type RelationCounts = { blocking: number; blocked: number }

export type FactoryView = {
  lanes: Board
  parents: Board | null
  parkedAndHeld: Board
  stats: Stats
  held: Hold[]
  someday: SomedayLine[]
  products: ProductRef[]
  relations: RelationCounts
  capacity: Capacity
  forgeHolds: ForgeHold[]
}

export type LaneChunk = { cards: BoardCard[]; cursor: LaneCursor | null }

export type InboxView = { you: InboxChunk }

export type InboxMore = { cards: BoardCard[]; cursor: InboxCursor | null }

export type TicketPage = {
  view: TicketView
  relations: TicketRelations | null
  feed: FeedItem[]
  steer: ConversationMessage[]
  builtShape: DriftLine[] | DiffLine[] | null
  may: boolean
}

export type TicketRefsView = TicketRefs

export type RunTarget = { recordId: number; stage: Stage }

export type ListedProduct = { id: number; name: string; workspace: number }

export type RequestCounts = { open: number; live: number; closed: number; mine: number }

export type RequestsView = {
  products: ListedProduct[]
  product: ListedProduct | null
  show: RequestFilter
  counts: RequestCounts | null
  list: RequestListRow[]
  cursor: RequestCursor | null
  staff: boolean
}

export type RequestsMore = { list: RequestListRow[]; cursor: RequestCursor | null }

export type ResumedDraft = { id: number; product: number; messages: ConversationMessage[]; draft: DraftView | null }

export type NewRequestView = {
  workspace: number | null
  products: ProductRef[]
  product: number | null
  resumed: ResumedDraft | null
}

export type RequestState = { messages: ConversationMessage[]; draft: DraftView | null }

export type Messages = { messages: ConversationMessage[] }

export type InsightsPageView = { view: InsightsView; analyticsUrl: string | null }

export type MemoryVersion = {
  id: number
  body: string
  author: string
  authorEmail: string | null
  reason: DocumentReason
  at: string
}

export type MemoryView = {
  products: MemoryProduct[]
  current: string
  choice: DocumentChoice
  body: string
  versions: MemoryVersion[]
  maxLines: number
  mayChange: boolean
  repoFiles: InstructionFilesView | null
}

export type RetroStartView = {
  products: MemoryProduct[]
  product: MemoryProduct
  last: Retro | null
  tags: string[]
  since: string | null
  range: { from: string; to: string } | null
  preview: { accepted: number; runs: number; questions: number } | null
} | null

export type RetroEntry = {
  id: string
  role: 'assistant' | 'owner'
  body: string
  proposals: Proposal[]
  opening: Opening | null
}

export type RetroView = {
  id: number
  label: string
  state: RetroState
  agreed: string[]
  entries: RetroEntry[]
  titles: Record<string, string>
  agreedProposals: Proposal[]
  opening: Opening
}

export type RetroOutcomeView = {
  id: number
  label: string
  applied: boolean
  outcome: Outcome
  repos: { product: string; factory: string }
  day: string
}

export type ReleasesPageView = { view: ReleasesView; panel: ReleasePanel | null }

export type AgentKeyRow = {
  id: number
  label: string
  prefix: string
  lastUsedAt: string | null
  revokedAt: string | null
}

export type ApiKeyView = { hasPersonalKey: boolean; keys: AgentKeyRow[]; sessions: SessionRow[] }

export type AuditRow = { id: number; at: string; kind: string; actor: string }

type Named = { id: number; name: string }

export type PersonRow = {
  id: number
  email: string
  role: string
  workspaces: Named[]
  assignments: { workspace: Named; scope: 'workspace' | 'products'; products: Named[] }[]
  locked: boolean
  githubLogin: string
  oidcLinked: boolean
  oidcSubject: string
}

export type AssignableWorkspace = { id: number; name: string; products: Named[] }

export type PeopleView = { people: PersonRow[]; assignable: AssignableWorkspace[] }

export type ConnectionRow = {
  inUse: boolean
  id: number
  name: string
  kind: string
  provider: string
  config: Record<string, string>
  status: 'failed' | 'ok' | 'none'
  detail: string
}

export type WebhookState = { hasSecret: boolean; deliveredAt: string | null }

export type PresetInfo = { required: string[]; hint: string }

export type ConnectionsView = {
  connections: ConnectionRow[]
  webhooks: Record<string, WebhookState>
  presets: Record<string, PresetInfo>
}

export type Health = {
  queued: number
  running: number
  failed: number
  oldestQueued: string | null
  forges: { name: string; limits: ForgeLimits }[]
  sources: { repo: string; polledAt: string | null; error: string | null }[]
}

export type Spend = { spentUsd: number; limitUsd: number | null }

export type HealthView = { health: Health; spend: Spend | null; gatewayOn: boolean }

export type WorkspaceSettings = {
  name: string
  slug: string
  budgetUnit: 'usd' | 'tokens'
  budgetUsd30d: number | null
  budgetTokens30d: number | null
  modelByTier: Record<string, string>
  modelChoices: (string | [string, string])[] | null
  placeholders: { cheap: string; standard: string; strong: string }
  tiersRequired: boolean
  spend: Spend | null
  gatewayOn: boolean
}

export type Prices = { enabled: boolean; status: PriceStatus | null }

export type GatewayStatus = { on: boolean; up: boolean | null; message: string | null; checkedAt: string | null }

export type ModelsView = { workspace: WorkspaceSettings; prices: Prices; gateway: GatewayStatus }

export type Tone = 'ok' | 'warn' | 'muted'

export type ProductRow = {
  id: number
  name: string
  slug: string
  deploy: { stagingUrl: string }
  pathSetsText: string
  state: 'observing' | 'active'
  tickets: number
  blocked: string
  repositories: { id: number; fullName: string }[]
  sources: { id: number; repo: string; connection: string; cursor: string; polledAt: string }[]
  setup: { rows: { id: string; label: string; word: string; tone: Tone }[]; open: number }
}

export type ProductsView = { connections: ProductRef[]; products: ProductRow[] }

export type ProductPageView = {
  product: ProductSettings
  readiness: ReadinessView | null
  connections: ProductRef[]
  alerts: AlertState
  forgeChecks: string[]
  danger: { tickets: number; blocked: string } | null
}

export type ConnectView = { product: ProductSettings; look: FirstLook }

export type ArchivedWorkspace = { id: number; name: string; slug: string; archivedAt: string; purgeAt: string }

export type DeleteImpact = { products: number; sessions: number; connections: number }

export type WorkspaceView = {
  settings: WorkspaceSettings | null
  archived: ArchivedWorkspace[]
  impact: DeleteImpact | null
  restoreDays: number
}
