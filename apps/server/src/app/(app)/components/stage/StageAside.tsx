import { CheckIcon } from 'lucide-react'
import type { ReactNode } from 'react'
import { cn } from '@/lib/utils'
import { planProgress, type RunStep } from '../../../../core/run/steps'
import type { TicketView } from '../../../../core/views/ticket'
import { workerOf } from '../../lib/factory'
import { usd } from '../../lib/format'
import { clock } from '../../lib/ticket'

type Box = 'done' | 'current' | 'open'

const BOX: Record<Box, string> = {
  done: 'bg-success text-card',
  current: 'border-[1.5px] border-primary bg-accent',
  open: 'border-[1.5px] border-border',
}

const HEADING = 'm-0 label uppercase text-muted-foreground'
const CARD = 'grid gap-2.5 rounded-xl border border-border bg-card px-5 py-4'

function Checks({ title, checks }: { title: string; checks: { text: string; state: Box }[] }) {
  return (
    <>
      <h2 className={HEADING}>{title}</h2>
      <ul className="m-0 grid list-none gap-2.5 p-0">
        {checks.map((check) => (
          <li key={check.text} data-state={check.state} className="flex items-start gap-2 leading-snug">
            <span
              aria-hidden
              className={cn(
                'mt-0.5 flex size-[18px] shrink-0 items-center justify-center rounded-[5px]',
                BOX[check.state],
              )}
            >
              {check.state === 'done' && <CheckIcon className="size-3" />}
            </span>
            <span className={cn(check.state === 'current' && 'font-semibold')}>
              {check.text}
              <span className="sr-only"> ({check.state})</span>
            </span>
          </li>
        ))}
      </ul>
    </>
  )
}

const builderRun = (view: TicketView) => view.runs.findLast((run) => run.role === 'builder' && run.stage === 'build')

const answerWords = (view: TicketView) =>
  view.record.decisions.flatMap((decision) => {
    if (decision.answer === undefined || decision.at === undefined) return []
    const label = decision.options.find((option) => option.id === decision.answer)?.label
    const who = decision.by === 'owner' ? 'You' : 'The factory'
    return [{ at: decision.at, who, text: `${decision.question} ${decision.text ?? label ?? decision.answer}` }]
  })

const contextWords = (run: NonNullable<ReturnType<typeof builderRun>>): string => {
  const { context } = run
  if (!context) return 'Brief'
  const parts = ['Brief']
  const memory = context.memory ?? []
  if (memory.length > 0) parts.push(`Memory (${memory.map((m) => m.scope).join(', ')})`)
  if (context.agentsFile.given) parts.push('AGENTS.md')
  if (context.similar.length > 0) parts.push(`${context.similar.length} related tickets`)
  return parts.join(', ')
}

function Plan({ view }: { view: TicketView }) {
  const run = builderRun(view)
  const steps: RunStep[] = run?.steps ?? []
  const finished = view.stage !== 'build' || run?.status === 'submitted'
  const plan = planProgress(view.record.plan.steps, steps, finished && run !== undefined)
  if (plan.length === 0) return null
  const done = plan.filter((step) => step.state === 'done').length
  return (
    <section className={CARD} aria-label="Plan">
      <Checks title={`Plan · ${done} of ${plan.length}`} checks={plan} />
    </section>
  )
}

const CAPTION = 'Ticked by the builder from its own checks. The verifier confirms later.'

function Criteria({ view }: { view: TicketView }) {
  const checks = builderRun(view)?.criteriaChecks ?? {}
  const verified = view.stage === 'ship' || view.stage === 'done'
  const rows = view.record.criteria.map((criterion) => ({
    text: criterion.text,
    state: criterion.status === 'met' || checks[criterion.id] === 'met' ? ('done' as const) : ('open' as const),
  }))
  return (
    <section className={CARD} aria-label="Criteria and constraints">
      {rows.length > 0 && <Checks title="Criteria" checks={rows} />}
      {rows.length > 0 && (
        <p className="small m-0 text-muted-foreground">{verified ? 'Confirmed by the verifier.' : CAPTION}</p>
      )}
      {view.record.constraints.length > 0 && (
        <>
          <h2 className={HEADING}>Constraints</h2>
          <ul className="m-0 grid gap-1.5 pl-5">
            {view.record.constraints.map((text) => (
              <li key={text} className="list-disc leading-snug">
                {text}
              </li>
            ))}
          </ul>
        </>
      )}
    </section>
  )
}

function Decisions({ view }: { view: TicketView }) {
  const entries = answerWords(view).sort((a, b) => b.at.localeCompare(a.at))
  return (
    <section className={CARD} aria-label="Decision log">
      <h2 className={HEADING}>Decision log</h2>
      {entries.length === 0 && <p className="small m-0 text-muted-foreground">No decision yet.</p>}
      {entries.map((entry) => (
        <p key={entry.at} className="m-0 leading-snug">
          <strong className="mono">{clock(entry.at)}</strong> {entry.who}: {entry.text}
        </p>
      ))}
    </section>
  )
}

const sessionWords = (leasedBy: string, model: string | null): string =>
  `${workerOf(leasedBy).name}${model ? `, ${model}` : ''}`

function Facts({ view, admin }: { view: TicketView; admin: boolean }) {
  const run = view.runs.findLast((r) => r.stage === view.stage) ?? view.runs.at(-1)
  if (!run) return null
  const rows: [string, string][] = [
    ['Run', `${run.stage} run ${run.id}${run.startedAt ? `, started ${clock(run.startedAt)}` : ''}`],
    ...(admin ? [['Cost so far (Admin)', usd(run.costUsd)] as [string, string]] : []),
    ['Context given', contextWords(run)],
    ...(run.leasedBy ? [['Session', sessionWords(run.leasedBy, run.model)] as [string, string]] : []),
  ]
  return (
    <section className={CARD} aria-label="Run facts">
      <h2 className={HEADING}>Run facts</h2>
      <dl className="m-0 grid gap-2">
        {rows.map(([label, value]) => (
          <div key={label}>
            <dt className="small text-muted-foreground">{label}</dt>
            <dd className="m-0">{value}</dd>
          </div>
        ))}
      </dl>
    </section>
  )
}

export function StageAside({ view, admin, children }: { view: TicketView; admin: boolean; children?: ReactNode }) {
  return (
    <aside aria-label="Plan, criteria and decisions" className="grid min-w-0 content-start gap-4">
      <Plan view={view} />
      <Criteria view={view} />
      <Decisions view={view} />
      <Facts view={view} admin={admin} />
      {children}
    </aside>
  )
}
