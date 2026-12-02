'use client'
import { makeAssistantToolUI } from '@assistant-ui/react'
import { createContext, useContext, type ReactNode } from 'react'
import type { DecisionModel } from '../../lib/inbox-decision'
import { DECISION_TOOL } from '../../lib/inbox-thread'
import { BriefChatContext } from './brief/brief-chat'
import { DecisionCard } from './DecisionCard'
import type { Pending, Staged } from './use-pending-decisions'

export const PendingContext = createContext<Pending | null>(null)

export const OwnAnswerContext = createContext<((text: string) => void) | undefined>(undefined)

export const ProposalDoneContext = createContext<() => void>(() => undefined)

type ProviderProps = { pending: Pending; onProposalDone: () => void; children: ReactNode }

export function PendingProvider({ pending, onProposalDone, children }: ProviderProps) {
  return (
    <PendingContext.Provider value={pending}>
      <ProposalDoneContext.Provider value={onProposalDone}>{children}</ProposalDoneContext.Provider>
    </PendingContext.Provider>
  )
}

function Rendered({ model }: { model: DecisionModel }) {
  const pending = useContext(PendingContext)
  const chat = useContext(BriefChatContext)
  const onOwn = useContext(OwnAnswerContext)
  if (!pending) return null
  const answering = chat ? { ...pending, stage: (staged: Staged) => pending.stage(chat.attach(staged)) } : pending
  return <DecisionCard model={model} pending={answering} onOwn={onOwn} />
}

export const DecisionToolUI = makeAssistantToolUI<DecisionModel, string>({
  toolName: DECISION_TOOL,
  render: ({ args }) => <Rendered model={args} />,
})
