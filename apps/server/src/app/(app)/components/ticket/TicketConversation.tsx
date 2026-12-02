'use client'
import type { ExternalStoreThreadListAdapter } from '@assistant-ui/react'
import { useCallback, useMemo, useState, type ReactNode } from 'react'
import type { ThreadModel } from '../../lib/inbox-thread'
import type { ChatTab } from '../../lib/ticket'
import type { ResultModel } from '../../lib/ticket-result'
import { BriefChatContext, useBriefChat, withBrief, type BriefChat } from '../inbox/brief/brief-chat'
import { BriefDocument } from '../inbox/brief/BriefDocument'
import { OwnAnswerContext, PendingProvider } from '../inbox/DecisionToolUI'
import { InboxThread } from '../inbox/InboxThread'
import { useInboxKeys } from '../inbox/use-inbox-keys'
import { intentsOf, useOutbox, withOutbox } from '../inbox/use-outbox'
import { useTicketDecisions } from '../inbox/use-ticket-decisions'
import type { Staged } from '../inbox/use-pending-decisions'
import { DecisionsSoFar } from './DecisionsSoFar'
import { DroppedRelationsContext } from './dropped-relations'
import { ResultDocument } from './ResultDocument'

const FRAME = ['grid items-start gap-4 pb-20', 'min-[1100px]:grid-cols-[minmax(0,1fr)_26rem]'].join(' ')

const CHAT = [
  'min-w-0 flex flex-col gap-2 min-[1100px]:sticky min-[1100px]:top-4 min-[1100px]:min-h-[calc(100dvh-2rem)]',
  '[&_.aui-thread-root]:h-auto [&_.aui-thread-root]:flex-1',
  '[&_[data-slot$=thread-viewport]]:overflow-visible',
  '[&_.aui-thread-viewport-footer]:bottom-4',
].join(' ')

const PILL = [
  'bg-primary text-primary-foreground fixed inset-x-4 bottom-4 z-30 rounded-full px-4 py-3 text-center',
  'min-[1100px]:hidden',
].join(' ')

type Props = {
  thread: ThreadModel
  tab: ChatTab
  result: ResultModel | null
  intake: ReactNode
  before: ReactNode
  after: ReactNode
}

const placeholderOf = ({ decision, brief, number }: ThreadModel): string => {
  if (decision?.ask === 'brief' || (brief !== null && brief.asks.length > 0)) return 'Ask about anything in the Brief'
  if (decision?.ask === 'result') return 'Ask about anything in the Result'
  return `Tell the factory what to do with #${number}`
}

const withDropped = (staged: Staged, dropped: number[]): Staged =>
  dropped.length > 0 && staged.input.ask === 'brief' && staged.input.choice === 'approve'
    ? { ...staged, input: { ...staged.input, dropRelations: dropped } }
    : staged

const NO_BRIEF = 'No Brief yet. The agent writes it after Intake.'
const NO_RESULT = 'No Result yet. It appears when the verifier has finished.'

type DocProps = Pick<Props, 'thread' | 'tab' | 'result' | 'intake'> & { chat: BriefChat }

function TicketDocument({ thread, tab, result, intake, chat }: DocProps) {
  if (intake !== null) return intake
  const open = thread.brief?.asks.find((ask) => chat.replies[ask.id] === undefined)
  if (tab === 'result') {
    return result ? <ResultDocument model={result} /> : <p className="text-muted-foreground m-0 py-6">{NO_RESULT}</p>
  }
  if (thread.brief === null) return <p className="text-muted-foreground m-0 py-6">{NO_BRIEF}</p>
  return (
    <>
      <DecisionsSoFar brief={thread.brief} chat={chat} />
      <BriefDocument brief={thread.brief} flash={chat.flash} asked={open?.part ?? null} />
    </>
  )
}

export function TicketConversation({ thread, tab, result, intake, before, after }: Props) {
  const pending = useTicketDecisions()
  const outbox = useOutbox(thread)
  const chat = useBriefChat(thread)
  const [dropped, setDropped] = useState<number[]>([])
  const drop = useCallback((index: number) => setDropped((now) => [...now, index]), [])
  const attach = useCallback((staged: Staged) => withDropped(chat.attach(staged), dropped), [chat, dropped])
  const chatWithDrops = useMemo(() => ({ ...chat, attach }), [chat, attach])
  useInboxKeys({})
  const intents = intentsOf({ pending, recordId: thread.recordId, proposal: outbox.proposal })
  const asked = useMemo(() => withBrief(thread, chat.replies), [thread, chat.replies])
  const messages = useMemo(
    () => withOutbox(asked, outbox.sent, intents),
    [asked, outbox.sent, intents.length, outbox.proposal],
  )
  const threadList: ExternalStoreThreadListAdapter = {
    threadId: thread.id,
    threads: [{ status: 'regular', id: thread.id, title: thread.title }],
  }
  const open = thread.brief?.asks.find((ask) => chat.replies[ask.id] === undefined)
  const frame = (conversation: ReactNode) => (
    <>
      <div className={FRAME}>
        <div className="min-w-0">
          {before}
          <TicketDocument thread={thread} tab={tab} result={result} intake={intake} chat={chat} />
          {after}
        </div>
        <aside id="chat" aria-label="Factory chat" className={CHAT}>
          {conversation}
        </aside>
      </div>
      {open && (
        <a href="#chat" className={PILL}>
          Question {open.index + 1} of {open.total}: answer in the chat
        </a>
      )}
    </>
  )
  return (
    <PendingProvider pending={pending} onProposalDone={outbox.clearProposal}>
      <BriefChatContext.Provider value={chatWithDrops}>
        <OwnAnswerContext.Provider value={outbox.send}>
          <DroppedRelationsContext.Provider value={drop}>
            <InboxThread
              messages={messages}
              suggestions={thread.suggestions}
              sending={outbox.busy}
              placeholder={placeholderOf(thread)}
              threadList={threadList}
              onSend={outbox.send}
              frame={frame}
            />
          </DroppedRelationsContext.Provider>
        </OwnAnswerContext.Provider>
      </BriefChatContext.Provider>
    </PendingProvider>
  )
}
