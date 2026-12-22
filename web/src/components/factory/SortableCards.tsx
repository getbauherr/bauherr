'use client'
import { SortableContext, verticalListSortingStrategy } from '@dnd-kit/sortable'
import { useId, useLayoutEffect, type ReactNode } from 'react'
import { useBoardDnd } from './board-dnd'
import type { MoveTo } from './card-controls'
import { LaneMoreButton } from './LaneMoreButton'
import { SortableItem } from './SortableItem'
import { useLaneMore, type LaneMore } from './useLaneMore'
import { useOrder, type Item } from './useOrder'

export type { LaneMore }

const TARGETS: Record<MoveTo, (index: number) => number> = { top: () => 0, up: (i) => i - 1, down: (i) => i + 1 }

export function SortableCards({ items, more }: { items: Item<ReactNode>[]; more?: LaneMore | undefined }) {
  const lane = useLaneMore(items, more)
  const laneId = useId()
  const lanes = useBoardDnd()?.lanes
  const { order, reorder, failed, status } = useOrder(lane.all, lane.total)
  useLayoutEffect(() => {
    lanes?.current.set(laneId, { order, reorder })
    return () => void lanes?.current.delete(laneId)
  })
  const ids = order.map((card) => card.id)
  return (
    <>
      <SortableContext id={laneId} items={ids} strategy={verticalListSortingStrategy}>
        <ul className="m-0 grid list-none grid-cols-[minmax(0,1fr)] gap-2 p-0">
          {order.map((card, index) => (
            <SortableItem
              key={card.id}
              card={card}
              first={index === 0}
              last={index === order.length - 1}
              onMove={(to) => void reorder(index, TARGETS[to](index))}
            />
          ))}
        </ul>
      </SortableContext>
      {lane.left > 0 && <LaneMoreButton left={lane.left} loading={lane.loading} load={lane.load} />}
      {failed && (
        <p role="alert" className="small text-destructive">Could not save the new order. The board was reloaded.</p>
      )}
      <p role="status" className="sr-only">{status}</p>
    </>
  )
}
