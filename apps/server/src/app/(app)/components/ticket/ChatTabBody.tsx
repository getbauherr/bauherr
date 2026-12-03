import Link from 'next/link'
import type { ReactNode } from 'react'
import { listMessages } from '../../../../core/conversations/store'
import { diffLines, driftOf } from '../../../../core/record/diff'
import { findSteerConversation } from '../../../../core/steer/store'
import type { TicketView } from '../../../../core/views/ticket'
import { ticketRefs } from '../../lib/refs'
import { payloadClient } from '../../lib/session'
import { threadOf } from '../../lib/inbox-thread'
import { waitingTab, type ChatTab } from '../../lib/ticket'
import { resultModelOf } from '../../lib/ticket-result'
import { DiffBlock } from './DiffBlock'
import { AnsweredDecisions } from './Decisions'
import { IntakeView } from './IntakeView'
import { ProposedRelations } from './ProposedRelations'
import { QuestionFacts } from './QuestionFacts'
import { ResultExceptions } from './ResultExceptions'
import { Section } from './Section'
import { StagingNow } from './StagingNow'
import { TicketConversation } from './TicketConversation'

type Props = {
  view: TicketView
  workspace: number
  tab: ChatTab
  proof: string | undefined
  may: boolean
  below?: ReactNode
}

const FRAME = 'grid gap-4 px-4 py-2'

function BriefExtras({ view, waits, may }: { view: TicketView; waits: boolean; may: boolean }) {
  const { record } = view
  const { repo } = record.source
  return (
    <div className={FRAME}>
      {view.fromReadiness !== null && (
        <p className="m-0">
          From the readiness check:{' '}
          <Link href={`/settings/products/${view.fromReadiness}`} className="text-primary hover:underline">
            {view.title}
          </Link>
        </p>
      )}
      <ProposedRelations relations={record.relations} repo={repo} removable={may && waits} />
      <AnsweredDecisions decisions={record.decisions.filter((d) => d.answer !== undefined)} repo={repo} />
    </div>
  )
}

function BuiltShape({ view }: { view: TicketView }) {
  const outline = view.record.result?.outline
  if (!outline) return null
  const { shape } = view.record
  return (
    <Section title="Built shape, compared with the approved brief">
      <DiffBlock lines={shape === '' ? diffLines(outline) : driftOf(shape, outline)} label="Built shape" />
    </Section>
  )
}

function ResultExtras({ view }: { view: TicketView }) {
  return (
    <div className={FRAME}>
      {view.adopted && view.pullRequest?.state !== 'merged' && (
        <p className="m-0">Accept the Result to merge the pull request and finish the ticket.</p>
      )}
      {view.staging && <StagingNow staging={view.staging} />}
      {view.deployUnconfirmed && <p className="m-0 text-muted-foreground">Deploy not confirmed.</p>}
      <ResultExceptions view={view} />
      <BuiltShape view={view} />
    </div>
  )
}

const questionOf = (view: TicketView, waits: boolean) =>
  view.card?.card === 'question' && waits ? <QuestionFacts view={view} card={view.card} /> : null

const resultOf = (view: TicketView, tab: ChatTab, proof: string | undefined) =>
  tab === 'result' && view.record.result !== null ? resultModelOf(view, proof) : null

const intakeOf = (view: TicketView, tab: ChatTab) =>
  tab === 'brief' && view.stage === 'intake' ? <IntakeView view={view} /> : null

export async function ChatTabBody({ view, workspace, tab, proof, may, below }: Props) {
  const payload = await payloadClient()
  const conversation = await findSteerConversation(payload, workspace, view.recordId)
  const steer = conversation === null ? [] : await listMessages(payload, conversation)
  const waits = waitingTab(view) === tab
  const thread = threadOf(may ? view : { ...view, card: null, decision: null }, await ticketRefs(), steer, tab)
  return (
    <TicketConversation
      key={thread.id}
      thread={thread}
      tab={tab}
      result={resultOf(view, tab, proof)}
      intake={intakeOf(view, tab)}
      before={questionOf(view, waits)}
      after={
        <>
          {tab === 'brief' ? <BriefExtras view={view} waits={waits} may={may} /> : <ResultExtras view={view} />}
          {below}
        </>
      }
    />
  )
}
