'use client'
import type { ExternalStoreThreadListAdapter } from '@assistant-ui/react'
import { useCallback, useEffect, useMemo, useState, type ReactNode } from 'react'
import type { AskModel } from '../../lib/inbox-brief'
import type { ThreadModel } from '../../lib/inbox-thread'
import type { ChatTab } from '../../lib/ticket'
import type { ResultModel } from '../../lib/ticket-result'
import { BriefChatContext, useBriefChat, type BriefChat } from '../inbox/brief/brief-chat'
import { BriefDocument } from '../inbox/brief/BriefDocument'
import { OwnAnswerContext, PendingProvider } from '../inbox/DecisionToolUI'
import { InboxThread } from '../inbox/InboxThread'
import { useInboxKeys } from '../inbox/use-inbox-keys'
import { intentsOf, useOutbox, withOutbox } from '../inbox/use-outbox'
import { useTicketDecisions } from '../inbox/use-ticket-decisions'
import type { Staged } from '../inbox/use-pending-decisions'
import { partOf } from '../../../../core/refine/refs'
import { DecisionsSoFar } from './DecisionsSoFar'
import { DroppedRelationsContext } from './dropped-relations'
import { OpenDecisionChip } from './OpenDecisionChip'
import { ResultDocument } from './ResultDocument'
import { useChatHeight } from './use-chat-height'

const FRAME = ['grid items-start gap-4 pb-20', 'min-[1100px]:grid-cols-[minmax(0,1fr)_26rem]'].join(' ')

const CHAT = [
  'min-w-0 flex flex-col gap-2',
  'min-[1100px]:sticky min-[1100px]:top-24 min-[1100px]:h-(--chat-height,calc(100dvh-7rem))',
  'max-[1099px]:[&_.aui-thread-root]:h-auto max-[1099px]:[&_.aui-thread-root]:flex-1',
  'max-[1099px]:[&_[data-slot$=thread-viewport]]:overflow-visible',
  'max-[1099px]:[&_.aui-thread-viewport-footer]:bottom-4',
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

type Shown = ThreadModel['messages']

const buriedLabel = ({ decision, brief, messages }: ThreadModel, shown: Shown, staged: boolean): string | null => {
  const askId = messages.find((message) => message.id?.startsWith('ask-'))?.id
  if (!decision || staged || askId === undefined || shown.at(-1)?.id === askId) return null
  return brief?.asks[0]?.question ?? decision.headline
}

const NO_BRIEF = 'No Brief yet. The agent writes it after Intake.'
const NO_RESULT = 'No Result yet. It appears when the verifier has finished.'

type DocProps = Pick<Props, 'thread' | 'tab' | 'result' | 'intake'> & { chat: BriefChat }

function TicketDocument({ thread, tab, result, intake, chat }: DocProps) {
  if (intake !== null) return intake
  const open = thread.brief?.asks[0]
  if (tab === 'result') {
    return result ? <ResultDocument model={result} /> : <p className="text-muted-foreground m-0 py-6">{NO_RESULT}</p>
  }
  if (thread.brief === null) return <p className="text-muted-foreground m-0 py-6">{NO_BRIEF}</p>
  return (
    <>
      <DecisionsSoFar brief={thread.brief} />
      <BriefDocument
        brief={thread.brief}
        flash={chat.flash}
        asked={open ? partOf(open.ref) : null}
        recordId={thread.recordId}
      />
    </>
  )
}

const ARRIVE_MS = 300

function useArrival(thread: ThreadModel, tab: ChatTab, result: ResultModel | null, chat: BriefChat) {
  const ref = tab === 'result' ? (result?.asked ?? null) : (thread.brief?.asks[0]?.ref ?? null)
  const { focus } = chat
  useEffect(() => {
    if (ref === null) return
    const timer = setTimeout(() => focus(ref), ARRIVE_MS)
    return () => clearTimeout(timer)
  }, [ref, focus])
}

const pillOf = ({ topics, index, total }: AskModel): string =>
  topics && topics.length > 0
    ? `${topics.length} open: answer in chat`
    : `Question ${index + 1} of ${total}: answer in the chat`

type FrameProps = { document: ReactNode; before: ReactNode; after: ReactNode; open: AskModel | undefined }

function Frame({ document, before, after, open, children }: FrameProps & { children: ReactNode }) {
  const chatRef = useChatHeight<HTMLElement>()
  return (
    <>
      <div className={FRAME}>
        <div className="min-w-0">
          {before}
          {document}
          {after}
        </div>
        <aside ref={chatRef} id="chat" aria-label="Factory chat" className={CHAT}>
          {children}
        </aside>
      </div>
      {open && (
        <a href="#chat" className={PILL}>
          {pillOf(open)}
        </a>
      )}
    </>
  )
}

export function TicketConversation({ thread, tab, result, intake, before, after }: Props) {
  const decisions = useTicketDecisions()
  const [dropped, setDropped] = useState<number[]>([])
  const drop = useCallback((index: number) => setDropped((now) => [...now, index]), [])
  const pending = { ...decisions, stage: (staged: Staged) => decisions.stage(withDropped(staged, dropped)) }
  const outbox = useOutbox(thread)
  const chat = useBriefChat(thread, pending)
  useInboxKeys({})
  useArrival(thread, tab, result, chat)
  const intents = intentsOf({ pending, recordId: thread.recordId, proposal: outbox.proposal })
  const sent = useMemo(() => (chat.sending ? [...outbox.sent, chat.sending] : outbox.sent), [outbox.sent, chat.sending])
  const messages = useMemo(
    () => withOutbox(thread.messages, sent, intents),
    [thread.messages, sent, intents.length, outbox.proposal],
  )
  const buried = buriedLabel(thread, messages, thread.decision ? thread.decision.key in pending.staged : false)
  const threadList: ExternalStoreThreadListAdapter = {
    threadId: thread.id,
    threads: [{ status: 'regular', id: thread.id, title: thread.title }],
  }
  const document = <TicketDocument thread={thread} tab={tab} result={result} intake={intake} chat={chat} />
  const frame = (conversation: ReactNode) => (
    <Frame document={document} before={before} after={after} open={thread.brief?.asks[0]}>
      {conversation}
    </Frame>
  )
  return (
    <PendingProvider pending={pending} onProposalDone={outbox.clearProposal}>
      <BriefChatContext.Provider value={chat}>
        <OwnAnswerContext.Provider value={outbox.send}>
          <DroppedRelationsContext.Provider value={drop}>
            <InboxThread
              messages={messages}
              suggestions={thread.suggestions}
              sending={outbox.busy || chat.busy}
              placeholder={placeholderOf(thread)}
              threadList={threadList}
              onSend={outbox.send}
              aboveComposer={buried === null ? undefined : <OpenDecisionChip label={buried} />}
              frame={frame}
            />
          </DroppedRelationsContext.Provider>
        </OwnAnswerContext.Provider>
      </BriefChatContext.Provider>
    </PendingProvider>
  )
}
