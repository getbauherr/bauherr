'use client'
import Link from 'next/link'
import { useRouter } from 'next/navigation'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { mergeRows, neighbour, type InboxRow, type Paging, type Waits } from '../../lib/inbox-entries'
import { Badge } from '../ui/badge'
import { Button } from '../ui/button'
import { Time } from '../Time'
import { ConnectHelp } from '../connect/ConnectHelp'
import { useInboxKeys } from './use-inbox-keys'
import { usePagedRows, type More } from './use-paged-rows'

const TONE: Record<Waits, 'warn' | 'destructive'> = {
  Brief: 'warn',
  Result: 'warn',
  Question: 'warn',
  Failed: 'destructive',
  Session: 'warn',
}

const ROW = [
  'grid items-center gap-x-4 gap-y-1 rounded-md px-3 py-3 outline-none hover:bg-accent',
  'focus-visible:ring-2 focus-visible:ring-ring aria-[current=true]:bg-accent',
  'grid-cols-[3.5rem_minmax(0,1fr)_auto] min-[900px]:grid-cols-[4rem_minmax(0,1fr)_6rem_6rem_6rem]',
].join(' ')

function RowLink({ row, active }: { row: InboxRow; active: boolean }) {
  return (
    <li data-inbox-row={row.id} className="border-b border-border last:border-b-0">
      <Link href={row.href} aria-current={active} className={ROW}>
        <span className="mono text-muted-foreground">#{row.number}</span>
        <span className="min-w-0 max-[899px]:col-span-2">
          <span className="font-medium">{row.title}</span>
          {row.sentence && <span className="small text-muted-foreground block">{row.sentence}</span>}
        </span>
        <span className="max-[899px]:col-start-2 max-[899px]:row-start-2">
          <Badge variant={TONE[row.waits]}>{row.waits}</Badge>
        </span>
        <span className="small text-muted-foreground max-[899px]:col-start-3 max-[899px]:row-start-2">
          {row.product}
        </span>
        <Time iso={row.since} className="mono text-muted-foreground whitespace-nowrap max-[899px]:hidden" />
      </Link>
      {row.role && (
        <div className="px-3 pb-3 min-[900px]:pl-[5rem]">
          <ConnectHelp role={row.role} />
        </div>
      )}
    </li>
  )
}

function LoadMore({ more }: { more: More }) {
  const sentinel = useRef<HTMLDivElement>(null)
  useEffect(() => {
    const node = sentinel.current
    if (!node) return undefined
    const watcher = new IntersectionObserver((seen) => seen[0]?.isIntersecting && more.load())
    watcher.observe(node)
    return () => watcher.disconnect()
  }, [more])
  return (
    <div ref={sentinel} className="flex items-center gap-3 px-3 py-2">
      <Button variant="outline" size="sm" onClick={more.load} disabled={more.loading} aria-busy={more.loading}>
        Show more
      </Button>
      <span className="small text-muted-foreground">{more.left} not shown</span>
    </div>
  )
}

type Props = { rows: InboxRow[]; paging: Paging }

export function InboxList({ rows: first, paging }: Props) {
  const router = useRouter()
  const paged = usePagedRows(paging)
  const rows = useMemo(() => mergeRows(first, paged.extras), [first, paged.extras])
  const [active, setActive] = useState<string | null>(rows[0]?.id ?? null)
  const current = rows.some((row) => row.id === active) ? active : (rows[0]?.id ?? null)
  const move = useCallback(
    (step: 1 | -1) => {
      const next = neighbour(rows, current, step)
      setActive(next)
      if (next !== null) {
        document.querySelector(`[data-inbox-row="${next}"]`)?.scrollIntoView({ block: 'nearest' })
      }
    },
    [rows, current],
  )
  const open = useCallback(() => {
    const row = rows.find((candidate) => candidate.id === current)
    if (row) router.push(row.href)
  }, [rows, current, router])
  useInboxKeys({ move, open })
  if (rows.length === 0) {
    return <p className="text-muted-foreground m-0 py-6">Nothing needs you. The factory asks again when it does.</p>
  }
  return (
    <>
      <ul className="m-0 grid list-none gap-0.5 p-0">
        {rows.map((row) => (
          <RowLink key={row.id} row={row} active={row.id === current} />
        ))}
      </ul>
      {paged.more.left > 0 && <LoadMore more={paged.more} />}
    </>
  )
}
