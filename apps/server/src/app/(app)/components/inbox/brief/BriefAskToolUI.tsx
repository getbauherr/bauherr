'use client'
import { makeAssistantToolUI } from '@assistant-ui/react'
import type { AskModel } from '../../../lib/inbox-brief'
import { AskCard, AskReceipt } from './AskCard'
import { ASK_TOOL, type Reply } from './brief-chat'

export const BriefAskToolUI = makeAssistantToolUI<AskModel, Reply>({
  toolName: ASK_TOOL,
  render: ({ args, result }) =>
    result === undefined ? <AskCard ask={args} /> : <AskReceipt ask={args} reply={result} />,
})
