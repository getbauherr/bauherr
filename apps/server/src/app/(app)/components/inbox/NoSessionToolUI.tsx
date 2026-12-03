'use client'
import { makeAssistantToolUI } from '@assistant-ui/react'
import { NO_SESSION_TOOL, type NoSessionArgs } from '../../lib/inbox-thread'
import { ConnectHelp } from '../connect/ConnectHelp'

export const NoSessionToolUI = makeAssistantToolUI<NoSessionArgs, string>({
  toolName: NO_SESSION_TOOL,
  render: ({ args }) => (
    <div role="status" className="grid gap-2">
      <p className="m-0">{args.sentence}</p>
      <ConnectHelp role={args.role} />
    </div>
  ),
})
