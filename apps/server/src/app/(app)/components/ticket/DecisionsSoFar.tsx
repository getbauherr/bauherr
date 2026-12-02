import { CheckIcon } from 'lucide-react'
import type { BriefModel } from '../../lib/inbox-brief'

export function DecisionsSoFar({ brief }: { brief: BriefModel }) {
  const { decided, asks } = brief
  if (decided.length === 0 || asks.length === 0) return null
  return (
    <div className="small flex w-full flex-wrap items-center gap-x-4 gap-y-1 px-4">
      <p className="mono text-muted-foreground m-0">
        Your decisions ({decided.length}/{decided.length + asks.length})
      </p>
      {decided.map((decision) => (
        <p key={decision.id} className="m-0 flex items-center gap-2">
          <CheckIcon className="text-ok size-3.5 shrink-0" aria-hidden />
          <span className="truncate">{decision.text}</span>
        </p>
      ))}
    </div>
  )
}
