'use client'
import { ArrowDownIcon } from 'lucide-react'
import { Button } from '../ui/button'

const jump = () =>
  document.querySelector('[data-open-decision]')?.scrollIntoView({ behavior: 'smooth', block: 'center' })

export function OpenDecisionChip({ label }: { label: string }) {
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
