'use client'
import { useEffect, useRef } from 'react'
import type { NoAgentHold } from '../../../../core/views/holds'
import { STAGE_NAMES } from '../../lib/factory'
import { ConnectHelp } from './ConnectHelp'

const plural = (n: number): string => (n === 1 ? 'run waits' : 'runs wait')

const BAR = [
  'sticky top-0 z-50 grid w-full gap-1 border-b border-warn bg-card px-4 py-2',
  'pt-[max(0.5rem,env(safe-area-inset-top))]',
].join(' ')

export function ConnectBar({ holds }: { holds: NoAgentHold[] }) {
  const bar = useRef<HTMLDivElement>(null)
  useEffect(() => {
    const root = document.documentElement.style
    const node = bar.current
    if (!node) {
      root.removeProperty('--hold-bar')
      return undefined
    }
    const measure = () => root.setProperty('--hold-bar', `${node.offsetHeight}px`)
    const watcher = new ResizeObserver(measure)
    watcher.observe(node)
    measure()
    return () => {
      watcher.disconnect()
      root.removeProperty('--hold-bar')
    }
  }, [holds.length])
  if (holds.length === 0) return null
  return (
    <div ref={bar} role="region" aria-label="No session connected" className={BAR}>
      {holds.map((hold) => (
        <p key={hold.role} className="small m-0 flex flex-wrap items-center gap-x-3 gap-y-1">
          <span>
            No {hold.role} is connected: {hold.queued} {plural(hold.queued)} (
            {hold.byStage.map((row) => `${STAGE_NAMES[row.stage]} ${row.queued}`).join(', ')}).
          </span>
          <ConnectHelp role={hold.role} />
        </p>
      ))}
    </div>
  )
}
