import type { TicketView } from '../../../../core/views/ticket'
import { RefText } from '../RefText'

const ENDED = ['submitted', 'failed', 'expired']

export function Handoff({ view }: { view: TicketView }) {
  const { handoff } = view.record
  const ended = view.runs.some((run) => run.stage === 'build' && ENDED.includes(run.status))
  if (handoff === '' || !ended) return null
  return (
    <section id="handoff" aria-label="Handoff" className="rounded-xl border border-border bg-card p-5">
      <h2 className="m-0 mb-2 text-base font-semibold">Handoff, written at the end of the run</h2>
      <pre className="mono m-0 whitespace-pre-wrap [overflow-wrap:anywhere]">
        <RefText text={handoff} repo={view.record.source.repo} />
      </pre>
    </section>
  )
}
