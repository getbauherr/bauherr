'use client'
import { CheckIcon } from 'lucide-react'
import type { BriefModel } from '../../lib/inbox-brief'
import { replyText, type BriefChat } from '../inbox/brief/brief-chat'

export function DecisionsSoFar({ brief, chat }: { brief: BriefModel; chat: BriefChat }) {
  const done = brief.asks.filter((ask) => chat.replies[ask.id] !== undefined)
  if (done.length === 0) return null
  return (
    <div className="small flex w-full flex-wrap items-center gap-x-4 gap-y-1 px-4">
      <p className="mono text-muted-foreground m-0">
        Your decisions ({done.length}/{brief.asks.length})
      </p>
      {done.map((ask) => (
        <p key={ask.id} className="m-0 flex items-center gap-2">
          <CheckIcon className="text-ok size-3.5 shrink-0" aria-hidden />
          <span className="truncate">{replyText(ask, chat.replies[ask.id])}</span>
        </p>
      ))}
    </div>
  )
}
