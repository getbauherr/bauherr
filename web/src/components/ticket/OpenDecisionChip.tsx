'use client'
import { ArrowDownIcon } from 'lucide-react'
import { useEffect, useState } from 'react'
import { Button } from '../ui/button'

const CARD = '[data-open-decision]'

const jump = () => document.querySelector(CARD)?.scrollIntoView({ behavior: 'smooth', block: 'center' })

function useCardOutOfView(): boolean {
  const [out, setOut] = useState(true)
  useEffect(() => {
    let seen: IntersectionObserver | null = null
    const attach = () => {
      seen?.disconnect()
      const card = document.querySelector(CARD)
      if (!card) return setOut(true)
      const viewport = card.closest('[data-slot$=thread-viewport]')
      const scrolls = viewport !== null && getComputedStyle(viewport).overflowY !== 'visible'
      seen = new IntersectionObserver(([entry]) => setOut(!entry?.isIntersecting), { root: scrolls ? viewport : null })
      seen.observe(card)
    }
    attach()
    const changes = new MutationObserver(attach)
    changes.observe(document.body, { childList: true, subtree: true })
    window.addEventListener('resize', attach)
    return () => {
      seen?.disconnect()
      changes.disconnect()
      window.removeEventListener('resize', attach)
    }
  }, [])
  return out
}

export function OpenDecisionChip({ label }: { label: string }) {
  const out = useCardOutOfView()
  if (!out) return null
  return (
    <Button
      type="button"
      variant="secondary"
      onClick={jump}
      className="small h-auto w-full justify-between gap-2 rounded-full px-4 py-2 font-normal"
    >
      <span className="min-w-0 truncate">Open: {label}</span>
      <span className="text-primary flex shrink-0 items-center gap-1">
        Jump
        <ArrowDownIcon className="size-3.5" aria-hidden />
      </span>
    </Button>
  )
}
