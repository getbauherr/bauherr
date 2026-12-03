'use client'
import {
  closestCenter,
  pointerWithin,
  DndContext,
  KeyboardSensor,
  MeasuringStrategy,
  PointerSensor,
  useSensor,
  useSensors,
  type Announcements,
  type CollisionDetection,
  type DragEndEvent,
  type UniqueIdentifier,
} from '@dnd-kit/core'
import { sortableKeyboardCoordinates } from '@dnd-kit/sortable'
import { createContext, useContext, useId, useRef, useState, type MutableRefObject, type ReactNode } from 'react'
import { INSTRUCTIONS } from './sort-announcements'
import type { Item } from './useOrder'

export const STAYS_IN_STAGE = 'A card stays in its stage. Drop it inside the stage to change its priority.'

export type LaneHandle = { order: Item<unknown>[]; reorder: (from: number, to: number) => Promise<void> }

type BoardDnd = { dragging: boolean; lanes: MutableRefObject<Map<string, LaneHandle>> }

const BoardDndContext = createContext<BoardDnd | null>(null)

export const useBoardDnd = (): BoardDnd | null => useContext(BoardDndContext)

const collide: CollisionDetection = (args) => {
  const within = pointerWithin(args)
  return within.length > 0 ? within : closestCenter(args)
}

const containerOf = (data: { sortable?: { containerId: UniqueIdentifier } } | undefined) =>
  data?.sortable?.containerId === undefined ? null : String(data.sortable.containerId)

const announcementsOf = (find: (id: UniqueIdentifier) => LaneHandle | undefined): Announcements => {
  const label = (id: UniqueIdentifier) => find(id)?.order.find((card) => card.id === id)?.label ?? 'ticket'
  const where = (id: UniqueIdentifier) => {
    const order = find(id)?.order ?? []
    return `position ${order.findIndex((card) => card.id === id) + 1} of ${order.length}`
  }
  return {
    onDragStart: ({ active }) => `Picked up ${label(active.id)}, ${where(active.id)}.`,
    onDragOver: ({ active, over }) => {
      if (!over) return undefined
      return find(over.id) === find(active.id) ? `${label(active.id)} is over ${where(over.id)}.` : STAYS_IN_STAGE
    },
    onDragEnd: ({ active, over }) =>
      over && find(over.id) === find(active.id)
        ? `Dropped ${label(active.id)} at ${where(over.id)}.`
        : `${label(active.id)} was dropped where it started.`,
    onDragCancel: ({ active }) => `Move cancelled. ${label(active.id)} stays at ${where(active.id)}.`,
  }
}

export function BoardDndProvider({ children }: { children: ReactNode }) {
  const dndId = useId()
  const lanes = useRef(new Map<string, LaneHandle>())
  const [dragging, setDragging] = useState(false)
  const [notice, setNotice] = useState('')
  const sensors = useSensors(
    useSensor(PointerSensor, { activationConstraint: { distance: 3 } }),
    useSensor(KeyboardSensor, { coordinateGetter: sortableKeyboardCoordinates }),
  )
  const find = (id: UniqueIdentifier) =>
    [...lanes.current.values()].find((lane) => lane.order.some((card) => card.id === id))
  const announcements = announcementsOf(find)
  const onDragEnd = ({ active, over }: DragEndEvent) => {
    setDragging(false)
    if (!over || active.id === over.id) return
    const from = containerOf(active.data.current)
    if (from === null || from !== containerOf(over.data.current)) {
      setNotice(STAYS_IN_STAGE)
      return
    }
    const lane = lanes.current.get(from)
    const ids = lane?.order.map((card) => card.id) ?? []
    void lane?.reorder(ids.indexOf(Number(active.id)), ids.indexOf(Number(over.id)))
  }
  return (
    <BoardDndContext.Provider value={{ dragging, lanes }}>
      <DndContext
        id={dndId}
        sensors={sensors}
        collisionDetection={collide}
        measuring={{ droppable: { strategy: MeasuringStrategy.Always } }}
        onDragStart={() => {
          setNotice('')
          setDragging(true)
        }}
        onDragEnd={onDragEnd}
        onDragCancel={() => setDragging(false)}
        accessibility={{ announcements, screenReaderInstructions: { draggable: INSTRUCTIONS } }}
      >
        {children}
      </DndContext>
      {notice && <p role="status" className="small text-muted-foreground">{notice}</p>}
    </BoardDndContext.Provider>
  )
}
