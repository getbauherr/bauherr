'use client'
import { useState } from 'react'
import { Button } from './ui/button'

type Props = { text: string; label?: string; size?: 'default' | 'sm'; className?: string }

export function CopyButton({ text, label = 'Copy', size = 'default', className }: Props) {
  const [copied, setCopied] = useState(false)
  return (
    <Button
      type="button"
      variant="outline"
      size={size}
      className={className}
      onClick={() => {
        void navigator.clipboard?.writeText(text)
        setCopied(true)
        setTimeout(() => setCopied(false), 1500)
      }}
    >
      {copied ? 'Copied' : label}
    </Button>
  )
}
