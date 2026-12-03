'use client'
import { useRouter } from 'next/navigation'
import { createContext, useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { toast } from 'sonner'
import { partOf } from '../../../../../core/refine/refs'
import {
  answerBriefQuestion,
  commentOnMockup,
  retryRefinement,
  type RefineResult,
} from '../../../(shell)/tickets/refine-actions'
import type { AskModel } from '../../../lib/inbox-brief'
import type { ThreadModel } from '../../../lib/inbox-thread'
import type { Pending, Staged } from '../use-pending-decisions'

export type Reply = { option: string } | { own: string }

export type Sending = { id: string; text: string }

export type BriefChat = {
  busy: boolean
  sending: Sending | null
  flash: string | null
  answer: (ask: AskModel, reply: Reply) => void
  retry: (failedIds: number[]) => void
  comment: (input: { recordId: number; attachment: number; x: number; y: number; text: string }) => void
  focus: (ref: string) => void
  approveAsIs: () => void
  approval: { staged: Staged; undo: () => void } | null
}

export const BriefChatContext = createContext<BriefChat | null>(null)

const FLASH_MS = 2200

export const replyText = (ask: AskModel, reply: Reply): string =>
  'own' in reply ? reply.own : (ask.options.find((o) => o.id === reply.option)?.label ?? reply.option)

function useFlash() {
  const [flash, setFlash] = useState<string | null>(null)
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null)
  const focus = useCallback((ref: string) => {
    const target = partOf(ref) === 'mockups' ? 'mockups' : ref
    document.getElementById(`ref-${target}`)?.scrollIntoView({ behavior: 'smooth', block: 'center' })
    setFlash(target)
    if (timer.current) clearTimeout(timer.current)
    timer.current = setTimeout(() => setFlash(null), FLASH_MS)
  }, [])
  return { flash, focus }
}

function useRefineCalls(thread: ThreadModel) {
  const router = useRouter()
  const [sending, setSending] = useState<Sending | null>(null)
  useEffect(() => setSending(null), [thread.id, thread.messages.length])
  const settle = useCallback(
    (result: { error?: string }) => {
      if (result.error) {
        toast.error(result.error)
        setSending(null)
      }
      router.refresh()
    },
    [router],
  )
  const { recordId } = thread
  const answer = useCallback(
    (ask: AskModel, reply: Reply) => {
      if (recordId === null) return
      setSending({ id: ask.id, text: replyText(ask, reply) })
      void answerBriefQuestion({ recordId, decisionId: ask.id, ref: ask.ref, ...reply }).then(settle)
    },
    [recordId, settle],
  )
  const retry = useCallback(
    (failedIds: number[]) => {
      if (recordId === null) return
      setSending({ id: `retry-${failedIds.join('-')}`, text: 'Trying again' })
      const again = (chain: Promise<RefineResult>, failedId: number) =>
        chain.then((last) => (last.error || last.failed ? last : retryRefinement({ recordId, failedId })))
      void failedIds.reduce(again, Promise.resolve<RefineResult>({})).then(settle)
    },
    [recordId, settle],
  )
  const comment = useCallback(
    (input: Parameters<BriefChat['comment']>[0]) => {
      setSending({ id: `pin-${input.attachment}`, text: input.text })
      void commentOnMockup(input).then(settle)
    },
    [settle],
  )
  return { sending, answer, retry, comment }
}

function useApproval(thread: ThreadModel, pending: Pending) {
  const approveAsIs = useCallback(() => {
    const { decision, recordId, number } = thread
    if (!decision || recordId === null || number === null) return
    const answers = Object.fromEntries(decision.answers.map(({ id, recommended }) => [id, recommended]))
    const input = { recordId, ask: decision.ask, seq: decision.seq, choice: 'approve', answers }
    pending.stage({ key: decision.key, recordId, number, receipt: 'Brief approved as it is', input })
  }, [thread, pending])
  const key = thread.decision?.key
  const staged = key === undefined ? undefined : pending.staged[key]
  const approval = useMemo(
    () => (staged === undefined || key === undefined ? null : { staged, undo: () => pending.undo(key) }),
    [staged, key, pending],
  )
  return { approveAsIs, approval }
}

export function useBriefChat(thread: ThreadModel, pending: Pending): BriefChat {
  const { flash, focus } = useFlash()
  const { sending, answer, retry, comment } = useRefineCalls(thread)
  const { approveAsIs, approval } = useApproval(thread, pending)
  return useMemo(
    () => ({ busy: sending !== null, sending, flash, answer, retry, comment, focus, approveAsIs, approval }),
    [sending, flash, answer, retry, comment, focus, approveAsIs, approval],
  )
}
