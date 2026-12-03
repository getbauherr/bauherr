import { CheckIcon } from 'lucide-react'
import Link from 'next/link'
import { cn } from '@/lib/utils'
import type { Stage } from '../../../../core/events'
import { STAGE_NAMES } from '../../lib/factory'
import { LiveDot } from '../LiveDot'
import { Badge } from '../ui/badge'

export type StageLinks = { href: (stage: Stage) => string; selected: Stage; waits: Stage | null }

type Props = { stage: Stage; steps: Stage[]; working?: boolean; links?: StageLinks }

const CIRCLE = 'flex size-6 shrink-0 items-center justify-center rounded-full border-2 text-xs font-semibold'

const circleOf = (at: number, index: number): string => {
  if (index < at) return 'border-success bg-success text-card'
  return index === at ? 'border-primary bg-accent text-primary' : 'border-border text-muted-foreground'
}

const LINK = 'rounded-md no-underline outline-none hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring'

const LABEL = 'flex items-center gap-2 border-b-2 px-2 py-1 font-semibold whitespace-nowrap'

function Step({
  name,
  at,
  index,
  working,
  waits,
}: {
  name: string
  at: number
  index: number
  working: boolean
  waits: boolean
}) {
  return (
    <>
      <span className={cn(CIRCLE, circleOf(at, index))}>
        {index < at ? <CheckIcon className="size-3.5" aria-hidden /> : index + 1}
      </span>
      {name}
      {index < at && <span className="sr-only"> (done)</span>}
      {index > at && <span className="sr-only"> (not started)</span>}
      {index === at && working && <LiveDot className="size-2 text-primary" />}
      {waits && <Badge variant="warn">Waits on you</Badge>}
    </>
  )
}

const toneOf = (index: number, at: number): string => {
  if (index > at) return 'text-muted-foreground'
  return index === at ? 'text-primary' : 'text-foreground'
}

const lineOf = (index: number, at: number): string =>
  cn('h-0.5 min-w-4 flex-1', index <= at ? 'bg-success' : 'bg-border')

type ItemProps = Props & { entry: Stage; index: number; at: number }

function Entry({ entry, index, at, working, links }: ItemProps) {
  const selected = links?.selected === entry
  const style = cn(LABEL, selected ? 'border-primary text-primary' : cn('border-transparent', toneOf(index, at)))
  const step = (
    <Step name={STAGE_NAMES[entry]} at={at} index={index} working={Boolean(working)} waits={links?.waits === entry} />
  )
  const current = index === at ? 'step' : undefined
  const mark = current ? 'true' : undefined
  if (!links || index > at) {
    return (
      <span aria-current={current} data-current={mark} className={style}>
        {step}
      </span>
    )
  }
  return (
    <Link
      href={links.href(entry)}
      aria-current={selected ? 'page' : current}
      data-current={mark}
      className={cn(style, LINK)}
    >
      {step}
    </Link>
  )
}

function Item(props: ItemProps) {
  return (
    <>
      {props.index > 0 && <li aria-hidden className={lineOf(props.index, props.at)} />}
      <li>
        <Entry {...props} />
      </li>
    </>
  )
}
export function StageStepper(props: Props) {
  const { stage, steps } = props
  const at = stage === 'done' ? steps.length : steps.indexOf(stage)
  return (
    <nav
      aria-label="Ticket stages"
      className="relative min-w-0 overflow-x-auto rounded-xl border border-border bg-card px-4 py-3"
    >
      <ol className="m-0 flex w-full min-w-max list-none items-center gap-x-3 p-0">
        {steps.map((entry, index) => (
          <Item key={entry} {...props} entry={entry} index={index} at={at} />
        ))}
      </ol>
    </nav>
  )
}
