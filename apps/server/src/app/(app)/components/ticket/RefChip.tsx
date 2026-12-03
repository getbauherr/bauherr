'use client'
import { ArrowUpRightIcon } from 'lucide-react'
import { useContext } from 'react'
import { BriefChatContext } from '../inbox/brief/brief-chat'
import { Button } from '../ui/button'

type Props = { target: { ref: string; label: string } }

export function RefChip({ target }: Props) {
  const chat = useContext(BriefChatContext)
  return (
    <Button
      type="button"
      variant="outline"
      size="sm"
      className="h-6 rounded-full px-2"
      onClick={() => chat?.focus(target.ref)}
    >
      {target.label}
      <ArrowUpRightIcon aria-hidden />
    </Button>
  )
}
