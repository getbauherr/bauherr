'use client'
import { createContext, useContext, useEffect, useState, type ReactNode } from 'react'
import { cn } from '@/lib/utils'
import type { Roles } from '../../lib/board-relations'
import type { CardRelations } from '../../../../core/views/relations'
import { GitBranch, Lock, TriangleAlert } from '../icons'
import { Button } from '../ui/button'

type Scope = { selected: number | null; toggle: (recordId: number) => void; roles: Record<number, Roles> }

const ScopeContext = createContext<Scope | null>(null)

export function RelationScope({ roles, children }: { roles: Record<number, Roles>; children: ReactNode }) {
  const [selected, setSelected] = useState<number | null>(null)
  useEffect(() => {
    if (selected === null) return
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') setSelected(null)
    }
    document.addEventListener('keydown', onKey)
    return () => document.removeEventListener('keydown', onKey)
  }, [selected])
  const toggle = (recordId: number) => setSelected((current) => (current === recordId ? null : recordId))
  return <ScopeContext.Provider value={{ selected, toggle, roles }}>{children}</ScopeContext.Provider>
}

const wordOf = (selected: Roles | undefined, recordId: number): string | null => {
  if (selected?.blockers.includes(recordId)) return 'Blocks this'
  if (selected?.blocked.includes(recordId)) return 'Blocked by this'
  return selected?.part.includes(recordId) ? 'Part of' : null
}

const TOGGLE = cn(
  'label relative z-10 h-auto gap-1 rounded-sm border-transparent px-1 py-0.5 font-normal text-muted-foreground',
  'aria-pressed:border-primary aria-pressed:bg-accent aria-pressed:text-primary',
)

const kindOf = (relations: CardRelations): { icon: ReactNode; count: number; title: string } | null => {
  if (relations.blocks.length) {
    return { icon: <TriangleAlert className="size-3" />, count: relations.blocks.length, title: 'Blocks' }
  }
  if (relations.blockedBy.length) {
    return { icon: <Lock className="size-3" />, count: relations.blockedBy.length, title: 'Blocked by' }
  }
  if (relations.parts) {
    return { icon: <GitBranch className="size-3" />, count: relations.parts.total, title: 'Parts' }
  }
  return null
}

const stateOf = (selected: number | null, recordId: number, word: string | null): string | null => {
  if (selected === null) return null
  if (selected === recordId) return 'selected'
  return word === null ? 'dim' : 'related'
}

type TagProps = { recordId: number; number: number; relations: CardRelations | null }

export function RelationTag({ recordId, number, relations }: TagProps) {
  const scope = useContext(ScopeContext)
  if (scope === null) return null
  const { selected, toggle, roles } = scope
  const word = selected === null || selected === recordId ? null : wordOf(roles[selected], recordId)
  const state = stateOf(selected, recordId, word)
  const kind = relations && kindOf(relations)
  return (
    <>
      {state !== null && <span hidden data-rel={state} />}
      {word !== null && <span className="label text-primary">{word}</span>}
      {kind && (
        <Button
          type="button"
          variant="ghost"
          size="xs"
          className={TOGGLE}
          aria-pressed={selected === recordId}
          aria-label={`${kind.title} ${kind.count}: related tickets of #${number}`}
          title={`${kind.title} ${kind.count}`}
          onClick={() => toggle(recordId)}
        >
          {kind.icon}
          {kind.count}
        </Button>
      )}
    </>
  )
}
