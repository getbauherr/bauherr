import type { ThreadMessageLike } from '@assistant-ui/react'
import type { ConversationMessage } from '../../../core/conversations/store'
import { resolveMention, type TicketRefs } from '../../../core/views/refs'
import type { TicketView } from '../../../core/views/ticket'
import { chipLabels, isQuestion } from '../../../core/refine/view'
import { briefOf, type AskModel, type BriefModel } from './inbox-brief'
import { decisionOf, type DecisionModel, type DecisionSource } from './inbox-decision'
import { ticketPath } from './inbox-entries'
import { SUGGESTIONS } from './inbox-words'
import { ago } from './format'
import { INTENT_TOOL, PROPOSAL_TOOL, type Proposal } from './inbox-steer'
import { noSessionSentence } from './no-session'
import { CLOSED_WORDS, STATUS_WORDS } from './status-words'
import { TAB_LABELS, waitingTab, type ChatTab } from './ticket'

export const DECISION_TOOL = 'decision'
export const ASK_TOOL = 'brief_question'
export const TURN_TOOL = 'refine_turn'
export const FAILED_TOOL = 'refine_failed'
export const DOWN_TOOL = 'refine_down'
export const DECIDED_LIMIT = 8

export type ThreadSource = DecisionSource &
  Pick<
    TicketView,
    | 'title'
    | 'status'
    | 'noSession'
    | 'closedAs'
    | 'events'
    | 'comments'
    | 'mockups'
    | 'noMockup'
    | 'stage'
    | 'refinement'
  >

export type Suggestion = { title: string; prompt: string }

export type ThreadModel = {
  id: string
  recordId: number | null
  number: number | null
  title: string
  messages: ThreadMessageLike[]
  decision: DecisionModel | null
  brief: BriefModel | null
  suggestions: Suggestion[]
}

export const linkRefs = (text: string, repo: string, refs: TicketRefs): string =>
  text.replace(/(?<![\w/&`])#(\d+)/g, (match, digits: string) => {
    const ticket = resolveMention(refs, repo, Number(digits), '#')
    return ticket ? `[\`${match}\`](${ticketPath(ticket.recordId)})` : match
  })

export const assistantText = (id: string, text: string): ThreadMessageLike => ({
  id,
  role: 'assistant',
  status: { type: 'complete', reason: 'stop' },
  content: [{ type: 'text', text }],
})

export const userText = (id: string, text: string): ThreadMessageLike => ({
  id,
  role: 'user',
  content: [{ type: 'text', text }],
})

const SKIPPED = ['request.commented']

export const decidedBefore = (view: ThreadSource): string[] =>
  view.events
    .filter((event) => event.actor === 'owner' && !SKIPPED.includes(event.type))
    .slice(-DECIDED_LIMIT)
    .map((event) => `${ago(event.at)}: ${event.label.replace(/^The owner/, 'You')}`)

const decidedMessage = (view: ThreadSource): ThreadMessageLike[] => {
  const lines = decidedBefore(view)
  if (lines.length === 0) return []
  const text = ['**What you decided before**', ...lines.map((line) => `- ${line}`)].join('\n')
  return [assistantText(`decided-${view.recordId}`, text)]
}

const factoryMessage = (view: ThreadSource): ThreadMessageLike[] => {
  const lines = view.events
    .filter((event) => event.type === 'result.accepted' && event.actor === 'factory')
    .map((event) => `- ${ago(event.at)}: ${event.label}`)
  if (lines.length === 0) return []
  return [assistantText(`factory-${view.recordId}`, ['**Decided by the factory**', ...lines].join('\n'))]
}

type Timed = { at: string; message: ThreadMessageLike }

const commentMessages = (view: ThreadSource): Timed[] =>
  view.comments.map((comment) => ({
    at: comment.at,
    message:
      comment.role === 'bauherr'
        ? userText(`comment-${comment.id}`, comment.text)
        : assistantText(`comment-${comment.id}`, `**${comment.author}**: ${comment.text}`),
  }))

const steerMessages = (steer: ConversationMessage[]): Timed[] =>
  steer.map((item) => ({
    at: item.createdAt,
    message: (item.role === 'user' ? userText : assistantText)(`steer-${item.id}`, item.text),
  }))

export type Chip = { ref: string; label: string }

export type TurnArgs = {
  id: number
  compact: boolean
  owner: { text: string; chip: Chip | null }
  reply: string
  refs: Chip[]
}

export type FailedArgs = { id: number; recordId: number; text: string; closed: boolean }

export type DownArgs = {
  recordId: number
  retryIds: number[]
  closed: boolean
  answers: { id: number; text: string; question: boolean }[]
}

const toolMessage = (id: string, toolName: string, args: TurnArgs | FailedArgs | DownArgs): ThreadMessageLike => ({
  id,
  role: 'assistant',
  status: { type: 'complete', reason: 'stop' },
  content: [{ type: 'tool-call', toolCallId: `call-${id}`, toolName, args }],
})

const refineMessages = (view: ThreadSource, tab: ChatTab): Timed[] => {
  if (tab !== 'brief') return []
  const { turns, failed } = view.refinement
  const done = turns.map((turn, index): Timed => {
    const [chip] = chipLabels(turn.owner.ref === null ? [] : [turn.owner.ref])
    const args: TurnArgs = {
      id: turn.id,
      compact: index < turns.length - 1,
      owner: { text: turn.owner.text, chip: chip ?? null },
      reply: turn.reply,
      refs: chipLabels(turn.refs),
    }
    return { at: turn.at, message: toolMessage(`refine-${turn.id}`, TURN_TOOL, args) }
  })
  const closed = view.closedAs !== null
  const broken = failed.filter((entry) => !entry.unreachable).map((entry): Timed => {
    const args: FailedArgs = { id: entry.id, recordId: view.recordId, text: entry.from.text, closed }
    return { at: entry.at, message: toolMessage(`refine-failed-${entry.id}`, FAILED_TOOL, args) }
  })
  return [...done, ...broken]
}

const downMessage = (view: ThreadSource, tab: ChatTab): ThreadMessageLike[] => {
  const down = view.refinement.failed.filter((entry) => entry.unreachable)
  if (tab !== 'brief' || down.length === 0) return []
  const answers = down.map((entry) => ({ id: entry.id, text: entry.from.text, question: isQuestion(entry.from) }))
  const args: DownArgs = {
    recordId: view.recordId,
    retryIds: answers.map((answer) => answer.id),
    closed: view.closedAs !== null,
    answers,
  }
  return [toolMessage(`refine-down-${view.recordId}`, DOWN_TOOL, args)]
}

const timeline = (items: Timed[]): ThreadMessageLike[] =>
  items.sort((a, b) => Date.parse(a.at) - Date.parse(b.at)).map((item) => item.message)

const statusMessage = (view: ThreadSource, other: ChatTab | null): ThreadMessageLike => {
  if (other !== null) {
    return assistantText(`status-${view.recordId}`, `Your decision is in the ${TAB_LABELS[other]} step.`)
  }
  if (view.noSession) {
    return assistantText(`status-${view.recordId}`, noSessionSentence(view.number, view.noSession))
  }
  const word = view.closedAs ? CLOSED_WORDS[view.closedAs] : STATUS_WORDS[view.status].word
  return assistantText(`status-${view.recordId}`, `${word}. Nothing needs you right now.`)
}

export const intentMessage = (args: { key: string; recordId: number; number: number }): ThreadMessageLike => ({
  id: `intent-${args.key}`,
  role: 'assistant',
  status: { type: 'complete', reason: 'stop' },
  content: [{ type: 'tool-call', toolCallId: `call-intent-${args.key}`, toolName: INTENT_TOOL, args }],
})

export const proposalMessage = (args: Proposal): ThreadMessageLike => ({
  id: `proposal-${args.id}`,
  role: 'assistant',
  status: { type: 'complete', reason: 'stop' },
  content: [{ type: 'tool-call', toolCallId: `call-proposal-${args.id}`, toolName: PROPOSAL_TOOL, args }],
})

export const decisionMessage = (decision: DecisionModel): ThreadMessageLike => ({
  id: `ask-${decision.key}`,
  role: 'assistant',
  status: { type: 'complete', reason: 'stop' },
  content: [{ type: 'tool-call', toolCallId: `call-${decision.key}`, toolName: DECISION_TOOL, args: decision }],
})

const askMessage = (key: string, ask: AskModel): ThreadMessageLike => ({
  id: `ask-${key}-${ask.id}`,
  role: 'assistant',
  status: { type: 'complete', reason: 'stop' },
  content: [{ type: 'tool-call', toolCallId: `call-${key}-${ask.id}`, toolName: ASK_TOOL, args: ask }],
})

const SEND_BACK = 'Send back'

const SEND_BACK_CHOICES = ['request-changes', 'send-back']

const sendBackLabelled = (decision: DecisionModel): DecisionModel => ({
  ...decision,
  options: decision.options.map((o) => (SEND_BACK_CHOICES.includes(o.choice) ? { ...o, label: SEND_BACK } : o)),
})

const linkedBy =
  (repo: string, refs: TicketRefs) =>
  (message: ThreadMessageLike): ThreadMessageLike =>
    message.role === 'assistant' && typeof message.content !== 'string'
      ? {
          ...message,
          content: message.content.map((part) =>
            part.type === 'text' ? { ...part, text: linkRefs(part.text, repo, refs) } : part,
          ),
        }
      : message

const briefModelOf = (view: ThreadSource, tab: ChatTab, briefing: boolean): BriefModel | null => {
  if (tab !== 'brief' || view.record.goal === '') return null
  const brief = briefOf(view)
  return { ...brief, asks: briefing ? brief.asks : [], pinnable: briefing }
}

const shownDecision = (view: ThreadSource, waits: ChatTab | null, tab: ChatTab): DecisionModel | null => {
  const shown = waits === tab ? decisionOf(view) : null
  return shown && (shown.ask === 'brief' || shown.ask === 'result') ? sendBackLabelled(shown) : shown
}

const NOW = new Date(8.64e15).toISOString()

const latest = (times: string[]): string => times.reduce((a, b) => (Date.parse(a) >= Date.parse(b) ? a : b))

const askedAt = (view: ThreadSource, refined: Timed[]): string => {
  const seq = view.card?.seq ?? 0
  const raised = seq > 0 ? (view.events[seq - 1]?.at ?? NOW) : NOW
  return latest([raised, ...refined.map((item) => item.at)])
}

const askedOf = (view: ThreadSource, decision: DecisionModel | null, brief: BriefModel | null, refined: Timed[]) => {
  if (!decision) return []
  const ask = brief?.asks[0]
  const message = ask ? askMessage(decision.key, ask) : decisionMessage(decision)
  return [{ at: askedAt(view, refined), message }]
}

export const threadOf = (
  view: ThreadSource,
  refs: TicketRefs,
  steer: ConversationMessage[],
  tab: ChatTab,
): ThreadModel => {
  const waits = waitingTab(view)
  const decision = shownDecision(view, waits, tab)
  const briefing = decision?.ask === 'brief'
  const status = decision ? [] : [statusMessage(view, waits)]
  const brief = briefModelOf(view, tab, briefing)
  const refined = refineMessages(view, tab)
  const asked = askedOf(view, decision, brief, refined)
  const body = [
    ...downMessage(view, tab),
    ...decidedMessage(view),
    ...factoryMessage(view),
    ...timeline([...commentMessages(view), ...steerMessages(steer), ...refined, ...asked]),
    ...status,
  ]
  return {
    id: `${view.recordId}:${tab}`,
    recordId: view.recordId,
    number: view.number,
    title: view.title,
    messages: body.map(linkedBy(view.record.source.repo, refs)),
    decision,
    brief,
    suggestions: decision && !briefing ? SUGGESTIONS : [],
  }
}
