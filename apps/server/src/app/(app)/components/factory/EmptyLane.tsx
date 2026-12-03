'use client'
import { useDroppable } from '@dnd-kit/core'
import { cn } from '@/lib/utils'
import { useBoardDnd } from './board-dnd'
import { LANE } from './lane-style'


type Props = { stage: string; name: string; count: string }

export function EmptyLane({ stage, name, count }: Props) {
  const dragging = useBoardDnd()?.dragging ?? false
  const { setNodeRef, isOver } = useDroppable({ id: `lane-${stage}`, disabled: !dragging })
  if (!dragging) return null
  return (
    <section
      ref={setNodeRef}
      aria-label={`${name}, empty`}
      data-drop-lane={stage}
      className={cn(
        LANE,
        'min-h-32 border border-dashed border-border md:min-w-0 md:flex-1 md:basis-0',
        isOver && 'border-primary bg-accent',
      )}
    >
      <h2 className="small m-0 flex flex-wrap items-baseline justify-between gap-x-2 px-1 font-semibold">
        <span>{name}</span>
        <span className="mono font-normal text-muted-foreground">{count}</span>
      </h2>
    </section>
  )
}
