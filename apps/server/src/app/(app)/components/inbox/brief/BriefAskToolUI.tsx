'use client'
import { makeAssistantToolUI } from '@assistant-ui/react'
import type { AskModel } from '../../../lib/inbox-brief'
import { ASK_TOOL } from '../../../lib/inbox-thread'
import { AskCard } from './AskCard'

export const BriefAskToolUI = makeAssistantToolUI<AskModel, string>({
  toolName: ASK_TOOL,
  render: ({ args }) => <AskCard ask={args} />,
})
