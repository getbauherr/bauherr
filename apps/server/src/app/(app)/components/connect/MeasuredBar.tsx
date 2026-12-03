'use client'
import { usePathname } from 'next/navigation'
import { useEffect, useRef, type ReactNode } from 'react'

const BAR = [
  'sticky top-0 z-50 grid w-full gap-1 border-b border-warn bg-card px-4 py-2',
  'pt-[max(0.5rem,env(safe-area-inset-top))]',
].join(' ')

export function MeasuredBar({ label, children }: { label: string; children: ReactNode }) {
  const bar = useRef<HTMLDivElement>(null)
  const hidden = (usePathname() ?? '').startsWith('/requests')
  useEffect(() => {
    const root = document.documentElement.style
    const node = bar.current
    if (hidden || !node) return undefined
    const measure = () => root.setProperty('--hold-bar', `${node.offsetHeight}px`)
    const watcher = new ResizeObserver(measure)
    watcher.observe(node)
    measure()
    return () => {
      watcher.disconnect()
      root.removeProperty('--hold-bar')
    }
  }, [hidden])
  if (hidden) return null
  return (
    <div ref={bar} role="region" aria-label={label} className={BAR}>
      {children}
    </div>
  )
}
