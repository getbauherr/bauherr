import Link from '@/components/Link'
import type { ReactNode } from 'react'
import type { TicketPage } from '@/api/types/pages'
import type { TicketView } from '@/core/views/ticket'
import { useTicketRefs } from '@/lib/shell-context'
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
  steer: TicketPage['steer']
  builtShape: TicketPage['builtShape']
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

function BuiltShape({ lines }: { lines: TicketPage['builtShape'] }) {
  if (!lines) return null
  return (
    <Section title="Built shape, compared with the approved brief">
      <DiffBlock lines={lines} label="Built shape" />
    </Section>
  )
}

function ResultExtras({ view, builtShape }: { view: TicketView; builtShape: TicketPage['builtShape'] }) {
  return (
    <div className={FRAME}>
      {view.adopted && view.pullRequest?.state !== 'merged' && (
        <p className="m-0">Accept the Result to merge the pull request and finish the ticket.</p>
      )}
      {view.staging && <StagingNow staging={view.staging} />}
      {view.deployUnconfirmed && <p className="m-0 text-muted-foreground">Deploy not confirmed.</p>}
      <ResultExceptions view={view} />
      <BuiltShape lines={builtShape} />
    </div>
  )
}

const questionOf = (view: TicketView, waits: boolean) =>
  view.card?.card === 'question' && waits ? <QuestionFacts view={view} card={view.card} /> : null

const resultOf = (view: TicketView, tab: ChatTab, proof: string | undefined) =>
  tab === 'result' && view.record.result !== null ? resultModelOf(view, proof) : null

const intakeOf = (view: TicketView, tab: ChatTab) =>
  tab === 'brief' && view.stage === 'intake' ? <IntakeView view={view} /> : null

export function ChatTabBody({ view, steer, builtShape, tab, proof, may, below }: Props) {
  const refs = useTicketRefs()
  const waits = waitingTab(view) === tab
  const thread = threadOf(may ? view : { ...view, card: null, decision: null }, refs, steer, tab)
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
          {tab === 'brief' ? <BriefExtras view={view} waits={waits} may={may} /> : <ResultExtras view={view} builtShape={builtShape} />}
          {below}
        </>
      }
    />
  )
}
