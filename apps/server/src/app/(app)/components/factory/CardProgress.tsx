import type { Progress } from '../../../../core/views/card-meta'

export function CardProgress({ progress: { step, of } }: { progress: Progress }) {
  return (
    <div className="flex items-center gap-2">
      <div
        role="progressbar"
        aria-label="Plan progress"
        aria-valuemin={0}
        aria-valuemax={of}
        aria-valuenow={step}
        className="h-1 flex-1 overflow-hidden rounded-full bg-secondary"
      >
        <div className="h-full rounded-full bg-primary" style={{ width: `${(step / of) * 100}%` }} />
      </div>
      <span className="small mono shrink-0 text-muted-foreground">step {step} of {of}</span>
    </div>
  )
}
