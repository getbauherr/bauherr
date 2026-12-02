'use client'
import type { ReactNode } from 'react'
import { cn } from '@/lib/utils'
import type { BriefModel, BriefPart } from '../../../lib/inbox-brief'
import { ImageGallery } from '../../ticket/ImageGallery'
import { MermaidBlock } from '../../ticket/MermaidBlock'
import { MockupFrame } from '../../ticket/MockupFrame'
import { Badge } from '../../ui/badge'

export type PartProps = {
  id: BriefPart
  title: string
  flash: BriefPart | null
  asked: BriefPart | null
  children: ReactNode
}

export function Part({ id, title, flash, asked, children }: PartProps) {
  return (
    <section
      id={`brief-${id}`}
      className={cn(
        'scroll-mt-4 rounded-xl border border-transparent p-4 transition-colors duration-300',
        asked === id && 'border-border',
        flash === id && 'border-primary bg-accent',
      )}
    >
      <div className="mb-2 flex items-center gap-2">
        <h2 className="m-0 text-lg font-bold">{title}</h2>
        {asked === id && <Badge variant="accent">Asked in the chat</Badge>}
      </div>
      {children}
    </section>
  )
}

const List = ({ items }: { items: readonly string[] }) => (
  <ul className="small m-0 grid list-disc gap-1.5 pl-5">
    {items.map((item) => (
      <li key={item}>{item}</li>
    ))}
  </ul>
)

function Mockups({ brief }: { brief: BriefModel }) {
  const pictures = brief.mockups.filter((mockup) => !mockup.html)
  return (
    <div className="grid gap-4">
      {brief.mockups.filter((mockup) => mockup.html).map((mockup) => (
        <MockupFrame key={mockup.id} mockup={mockup} />
      ))}
      <ImageGallery images={pictures} captions cropped />
    </div>
  )
}

type Props = { brief: BriefModel; flash: BriefPart | null; asked: BriefPart | null }

export function BriefDocument({ brief, flash, asked }: Props) {
  const p = { flash, asked }
  return (
    <article className="grid min-w-0 gap-2">
      <Part id="goal" title="Goal" {...p}>
        <p className="m-0">{brief.goal}</p>
      </Part>
      {brief.mockups.length > 0 && (
        <Part id="mockups" title="Mockups" {...p}>
          <Mockups brief={brief} />
        </Part>
      )}
      {brief.flow !== '' && (
        <Part id="flow" title="Flow" {...p}>
          <MermaidBlock source={brief.flow} />
        </Part>
      )}
      <Part id="criteria" title="Criteria" {...p}>
        <ol className="small m-0 grid list-none gap-2 p-0">
          {brief.criteria.map((criterion) => (
            <li key={criterion.id} className="flex gap-3">
              <span className="mono text-muted-foreground">{criterion.id.toUpperCase()}</span>
              <span>{criterion.text}</span>
            </li>
          ))}
        </ol>
      </Part>
      {brief.plan.length > 0 && (
        <Part id="plan" title="Plan" {...p}>
          <ol className="small m-0 grid list-decimal gap-1.5 pl-5">
            {brief.plan.map((step) => (
              <li key={step}>{step}</li>
            ))}
          </ol>
        </Part>
      )}
      <Part id="risk" title="Risk" {...p}>
        <p className="small m-0">{brief.risk}</p>
      </Part>
      <Part id="out" title="Out of scope" {...p}>
        {brief.outOfScope.length > 0 ? <List items={brief.outOfScope} /> : <p className="small m-0">Nothing listed.</p>}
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
