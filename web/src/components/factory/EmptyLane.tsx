'use client'
import { useDroppable } from '@dnd-kit/core'
import { cn } from '@/lib/utils'
import { LANE } from './lane-style'

type Props = { stage: string; name: string; count: string }

export function EmptyLane({ stage, name, count }: Props) {
  const { setNodeRef } = useDroppable({ id: `lane-${stage}` })
  return (
    <section
      ref={setNodeRef}
      aria-labelledby={`stage-${stage}`}
      data-empty-lane={stage}
      className={cn(LANE, 'md:min-h-24 md:min-w-0 md:flex-1 md:basis-0')}
    >
      <h2
        id={`stage-${stage}`}
        className="small m-0 flex flex-wrap items-baseline justify-between gap-x-2 px-1 font-semibold"
      >
        <span>{name}</span>
        <span className="mono font-normal text-muted-foreground">{count}</span>
      </h2>
    </section>
  )
}
