'use client'
import { useState } from 'react'
import { cn } from '@/lib/utils'
import { Button } from '../ui/button'

export const TERMINAL_TAIL = 8

const FAIL = /\b(fail(ed|ure|ures)?|error|errors|fatal)\b/i
const ZERO = /\b(0 (fail\w*|error\w*)|(fail\w*|error\w*) 0)\b/gi
const PASS = /(\bpass(ed|es)?\b|\bsuccess\w*|\bhealthy\b|✓|\bok\b)/i
const WARN = /\bwarn(ing)?\b/i

export const toneOf = (line: string): 'prompt' | 'fail' | 'warn' | 'pass' | 'plain' => {
  if (line.startsWith('$')) return 'prompt'
  const text = line.replace(ZERO, '')
  if (FAIL.test(text)) return 'fail'
  if (WARN.test(text)) return 'warn'
  return PASS.test(text) ? 'pass' : 'plain'
}

const TONES = {
  prompt: 'text-[#9aa0b8]',
  fail: 'text-[#f87171]',
  warn: 'text-[#fbbf24]',
  pass: 'text-[#4ade80]',
  plain: 'text-[#d6d9e6]',
}

export function Terminal({ text }: { text: string }) {
  const [all, setAll] = useState(false)
  const lines = text.split('\n')
  const cut = !all && lines.length > TERMINAL_TAIL
  const shown = cut ? lines.slice(-TERMINAL_TAIL) : lines
  return (
    <div className="grid gap-1">
      <pre
        aria-label="Proof output"
        className="mono m-0 overflow-x-auto rounded-md bg-[#14161f] p-3 whitespace-pre-wrap"
      >
        {shown.map((line, index) => (
          <span key={index} className={cn('block', TONES[toneOf(line)])}>
            {line}
          </span>
        ))}
      </pre>
      {lines.length > TERMINAL_TAIL && (
        <Button variant="ghost" size="sm" className="justify-self-start" onClick={() => setAll(!all)}>
          {all ? `Show last ${TERMINAL_TAIL} lines` : `Show all ${lines.length} lines`}
        </Button>
      )}
    </div>
  )
}
