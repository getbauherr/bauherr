'use client'
import { X } from 'lucide-react'
import { useContext, useState, type ReactNode } from 'react'
import { Button } from '../ui/button'
import { DroppedRelationsContext } from './dropped-relations'

type Props = { index: number; name: string; removable: boolean; children: ReactNode }

export function RelationRow({ index, name, removable, children }: Props) {
  const [removed, setRemoved] = useState(false)
  const drop = useContext(DroppedRelationsContext)
  if (removed) return null
  return (
    <li className="flex items-baseline gap-2">
      <span className="min-w-0 flex-1">{children}</span>
      {removable && (
        <Button
          type="button"
          variant="ghost"
          size="icon-xs"
          aria-label={`Remove: ${name}`}
          className="text-muted-foreground hover:text-foreground"
          onClick={() => {
            setRemoved(true)
            drop(index)
          }}
        >
          <X aria-hidden className="size-4" />
        </Button>
      )}
    </li>
  )
}
