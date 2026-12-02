'use client'
import type { ThreadMessageLike } from '@assistant-ui/react'
import { createContext, useCallback, useMemo, useState } from 'react'
import type { AskModel, BriefPart } from '../../../lib/inbox-brief'
import { decisionMessage, type ThreadModel } from '../../../lib/inbox-thread'
import type { Staged } from '../use-pending-decisions'

export const ASK_TOOL = 'brief_question'

export type Reply = { option: string } | { own: string }
export type Replies = Record<string, Reply>

export type BriefChat = {
  replies: Replies
  flash: BriefPart | null
  answer: (id: string, reply: Reply) => void
  jump: (part: BriefPart) => void
  attach: (staged: Staged) => Staged
}

export const BriefChatContext = createContext<BriefChat | null>(null)

const FLASH_MS = 2200

export const replyText = (ask: AskModel, reply: Reply): string =>
  'own' in reply ? reply.own : (ask.options.find((o) => o.id === reply.option)?.label ?? reply.option)

const askMessage = (key: string, ask: AskModel, reply: Reply | undefined): ThreadMessageLike => ({
  id: `ask-${key}-${ask.id}`,
  role: 'assistant',
  status: { type: 'complete', reason: 'stop' },
  content: [
    {
      type: 'tool-call',
      toolCallId: `call-${key}-${ask.id}`,
      toolName: ASK_TOOL,
      args: ask,
      ...(reply === undefined ? {} : { result: reply }),
    },
  ],
})

export const withBrief = (thread: ThreadModel, replies: Replies): ThreadMessageLike[] => {
  const { brief, decision } = thread
  if (brief === null || decision === null) return thread.messages
  const asked = decisionMessage(decision)
  const out = thread.messages.filter((message) => message.id !== asked.id)
  for (const ask of brief.asks) {
    const reply = replies[ask.id]
    out.push(askMessage(decision.key, ask, reply))
    if (reply === undefined) return out
  }
  return [...out, asked]
}

const payloadOf = (replies: Replies) => {
  const entries = Object.entries(replies)
  const answers = Object.fromEntries(entries.flatMap(([id, r]) => ('option' in r ? [[id, r.option]] : [])))
  const ownAnswers = Object.fromEntries(entries.flatMap(([id, r]) => ('own' in r ? [[id, r.own]] : [])))
  return {
    ...(Object.keys(answers).length > 0 ? { answers } : {}),
    ...(Object.keys(ownAnswers).length > 0 ? { ownAnswers } : {}),
  }
}

export function useBriefChat(thread: ThreadModel): BriefChat {
  const key = thread.decision?.key ?? thread.id
  const [held, setHeld] = useState<{ key: string; replies: Replies }>({ key, replies: {} })
  const [flash, setFlash] = useState<BriefPart | null>(null)
  const replies = held.key === key ? held.replies : {}
  const answer = useCallback(
    (id: string, reply: Reply) => setHeld({ key, replies: { ...replies, [id]: reply } }),
    [key, replies],
  )
  const jump = useCallback((part: BriefPart) => {
    document.getElementById(`brief-${part}`)?.scrollIntoView({ behavior: 'smooth', block: 'start' })
    setFlash(part)
    setTimeout(() => setFlash(null), FLASH_MS)
  }, [])
  const attach = useCallback(
    (staged: Staged): Staged =>
      staged.input.ask === 'brief' && staged.input.choice === 'approve'
        ? { ...staged, input: { ...staged.input, ...payloadOf(replies) } }
        : staged,
    [replies],
  )
  return useMemo(() => ({ replies, flash, answer, jump, attach }), [replies, flash, answer, jump, attach])
}
