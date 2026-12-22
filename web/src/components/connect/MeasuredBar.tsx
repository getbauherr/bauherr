'use client'
import { useLocation } from 'react-router'
import { useEffect, useRef, type ReactNode } from 'react'

const BAR = [
  'grid w-full gap-1 border-b border-warn bg-card px-4 py-2',
  'pt-[max(0.5rem,env(safe-area-inset-top))]',
].join(' ')

export function MeasuredBar({ label, children }: { label: string; children: ReactNode }) {
  const bar = useRef<HTMLDivElement>(null)
  const hidden = (useLocation().pathname ?? '').startsWith('/requests')
  useEffect(() => {
    const root = document.documentElement.style
    const node = bar.current
    if (hidden || !node) return undefined
    const measure = () => {
      root.setProperty('--hold-bar', `${Math.max(0, Math.round(node.getBoundingClientRect().bottom))}px`)
      root.setProperty('--hold-bar-height', `${node.offsetHeight}px`)
    }
    const watcher = new ResizeObserver(measure)
    watcher.observe(node)
    window.addEventListener('scroll', measure, { passive: true })
    measure()
    return () => {
      watcher.disconnect()
      window.removeEventListener('scroll', measure)
      root.removeProperty('--hold-bar')
      root.removeProperty('--hold-bar-height')
    }
  }, [hidden])
  if (hidden) return null
  return (
    <div ref={bar} role="region" aria-label={label} className={BAR}>
      {children}
    </div>
  )
}
