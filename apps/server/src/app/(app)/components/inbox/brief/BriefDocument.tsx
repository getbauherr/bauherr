'use client'
import { useContext, type ReactNode } from 'react'
import { cn } from '@/lib/utils'
import type { BriefModel, BriefPart, LineMark, RemovedLine } from '../../../lib/inbox-brief'
import { ImageGallery } from '../../ticket/ImageGallery'
import { MermaidBlock } from '../../ticket/MermaidBlock'
import type { PinComment } from '../../ticket/PinnableStage'
import { Badge } from '../../ui/badge'
import { BriefChatContext } from './brief-chat'

const MARKS: Record<LineMark['kind'], string> = {
  changed: 'changed by your answer',
  added: 'added by your answer',
  removed: 'removed by your answer',
}

const TINT: Record<LineMark['kind'], string> = {
  changed: 'border-primary bg-accent',
  added: 'border-primary bg-accent',
  removed: 'border-destructive bg-destructive/10 text-muted-foreground line-through',
}

const FOCUS = 'border-primary bg-accent'

export function MarkBadge({ mark }: { mark: LineMark | undefined }) {
  if (!mark) return null
  return <Badge variant={mark.kind === 'removed' ? 'destructive' : 'accent'}>{MARKS[mark.kind]}</Badge>
}

export type PartProps = {
  id: BriefPart
  title: string
  flash: string | null
  asked: BriefPart | null
  mark?: LineMark | undefined
  children: ReactNode
}

export function Part({ id, title, flash, asked, mark, children }: PartProps) {
  return (
    <section
      id={`ref-${id}`}
      data-focused={flash === id}
      className={cn(
        'scroll-mt-40 rounded-xl border border-transparent p-4 transition-colors duration-300',
        asked === id && 'border-border',
        mark && TINT[mark.kind],
        flash === id && FOCUS,
      )}
    >
      <div className="mb-2 flex flex-wrap items-center gap-2">
        <h2 className="m-0 text-lg font-bold">{title}</h2>
        {asked === id && <Badge variant="accent">Asked in the chat</Badge>}
        <MarkBadge mark={mark} />
      </div>
      {children}
    </section>
  )
}

type LineProps = { id: string; mark?: LineMark | undefined; flash: string | null; children: ReactNode }

export function Line({ id, mark, flash, children }: LineProps) {
  return (
    <li
      id={`ref-${id}`}
      data-focused={flash === id}
      className={cn(
        'small grid scroll-mt-40 gap-1 rounded-md border-l-2 border-transparent px-3 py-1.5 transition-colors',
        mark && TINT[mark.kind],
        flash === id && FOCUS,
      )}
    >
      {mark?.old !== undefined && mark.kind === 'changed' && (
        <span className="text-muted-foreground line-through">{mark.old}</span>
      )}
      <span className="flex flex-wrap items-baseline gap-x-3 gap-y-1">{children}</span>
    </li>
  )
}

const Prefix = ({ children }: { children: string }) => <span className="mono text-muted-foreground">{children}</span>

function Removed({ line }: { line: RemovedLine }) {
  return (
    <Line id={line.id} mark={{ kind: 'removed' }} flash={null}>
      <Prefix>{line.label}</Prefix>
      <span className="min-w-0 flex-1 basis-48">{line.text}</span>
      <MarkBadge mark={{ kind: 'removed' }} />
    </Line>
  )
}

type Pins = { recordId: number | null }

function Mockups({ brief, recordId }: { brief: BriefModel } & Pins) {
  const chat = useContext(BriefChatContext)
  const pinning =
    brief.pinnable && recordId !== null
      ? {
          pins: brief.pins,
          onComment: (input: PinComment) => chat?.comment({ recordId, ...input }),
        }
      : undefined
  return <ImageGallery images={brief.mockups} captions pinning={pinning} />
}

type Props = { brief: BriefModel; flash: string | null; asked: BriefPart | null; recordId: number | null }

const textOf = (brief: BriefModel, ref: string): LineMark | undefined => brief.marks[ref]

function Criteria({ brief, flash }: { brief: BriefModel; flash: string | null }) {
  return (
    <ol className="m-0 grid list-none gap-1 p-0">
      {brief.criteria.map((criterion) => (
        <Line key={criterion.id} id={criterion.id} mark={textOf(brief, criterion.id)} flash={flash}>
          <Prefix>{criterion.id.toUpperCase()}</Prefix>
          <span className="min-w-0 flex-1 basis-48">{criterion.text}</span>
          <MarkBadge mark={textOf(brief, criterion.id)} />
        </Line>
      ))}
      {brief.removed.filter((line) => line.part === 'criteria').map((line) => <Removed key={line.id} line={line} />)}
    </ol>
  )
}

function Plan({ brief, flash }: { brief: BriefModel; flash: string | null }) {
  return (
    <ol className="m-0 grid list-none gap-1 p-0">
      {brief.plan.map((step, index) => (
        <Line key={step.ref} id={step.ref} mark={textOf(brief, step.ref)} flash={flash}>
          <Prefix>{`S${index + 1}`}</Prefix>
          <span className="min-w-0 flex-1 basis-48">{step.text}</span>
          <MarkBadge mark={textOf(brief, step.ref)} />
        </Line>
      ))}
      {brief.removed.filter((line) => line.part === 'plan').map((line) => <Removed key={line.id} line={line} />)}
    </ol>
  )
}

const List = ({ items }: { items: readonly string[] }) => (
  <ul className="small m-0 grid list-disc gap-1.5 pl-5">
    {items.map((item) => (
      <li key={item}>{item}</li>
    ))}
  </ul>
)

export function BriefDocument({ brief, flash, asked, recordId }: Props) {
  const p = { flash, asked }
  return (
    <article className="grid min-w-0 gap-2 min-[1100px]:pb-[45dvh]">
      <Part id="goal" title="Goal" mark={textOf(brief, 'goal')} {...p}>
        <p className="m-0">{brief.goal}</p>
      </Part>
      {brief.mockups.length > 0 && (
        <Part id="mockups" title="Mockups" mark={textOf(brief, 'mockups')} {...p}>
          <Mockups brief={brief} recordId={recordId} />
        </Part>
      )}
      {brief.flow !== '' && (
        <Part id="flow" title="Flow" {...p}>
          <MermaidBlock source={brief.flow} />
        </Part>
      )}
      <Part id="criteria" title="Criteria" {...p}>
        <Criteria brief={brief} flash={flash} />
      </Part>
      {(brief.plan.length > 0 || brief.removed.some((line) => line.part === 'plan')) && (
        <Part id="plan" title="Plan" {...p}>
          <Plan brief={brief} flash={flash} />
        </Part>
      )}
      <Part id="risk" title="Risk" mark={textOf(brief, 'risk')} {...p}>
        <p className="small m-0">{brief.risk}</p>
      </Part>
      <Part id="out" title="Out of scope" mark={textOf(brief, 'out')} {...p}>
        {brief.outOfScope.length > 0 ? <List items={brief.outOfScope} /> : <p className="small m-0">Nothing listed.</p>}
        {brief.removed
          .filter((line) => line.part === 'out')
          .map((line) => (
            <p key={line.id} className="small text-muted-foreground m-0 mt-1 line-through">
              {line.text}
            </p>
          ))}
      </Part>
      {brief.shape !== '' && (
        <Part id="shape" title="Shape" {...p}>
          <details>
            <summary className="small text-muted-foreground cursor-pointer">Files this will touch</summary>
            <pre className="mono bg-secondary mt-2 mb-0 overflow-x-auto rounded-md p-3">{brief.shape}</pre>
          </details>
        </Part>
      )}
    </article>
  )
}
