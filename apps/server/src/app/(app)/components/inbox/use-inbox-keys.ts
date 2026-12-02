'use client'
import { useEffect } from 'react'

const COMPOSER = '.aui-composer-input'
const TYPING = 'input, select, textarea, [contenteditable]:not([contenteditable="false"])'
const DIALOG = '[role="dialog"], [role="alertdialog"]'

const ignored = (event: KeyboardEvent): boolean =>
  event.defaultPrevented ||
  event.ctrlKey ||
  event.metaKey ||
  event.altKey ||
  (event.target instanceof Element && event.target.closest(TYPING) !== null) ||
  document.querySelector(DIALOG) !== null

type Keys = { move?: (step: 1 | -1) => void; open?: () => void }

const onButtonOrLink = (event: KeyboardEvent): boolean =>
  event.target instanceof Element && event.target.closest('a, button') !== null

const handle = (event: KeyboardEvent, { move, open }: Keys) => {
  if (event.key === '/') {
    event.preventDefault()
    document.querySelector<HTMLTextAreaElement>(COMPOSER)?.focus()
  }
  if (move && (event.key === 'j' || event.key === 'k')) move(event.key === 'j' ? 1 : -1)
  if (open && event.key === 'Enter' && !onButtonOrLink(event)) open()
}

export function useInboxKeys({ move, open }: Keys) {
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (!ignored(event)) handle(event, { move, open })
    }
    document.addEventListener('keydown', onKey)
    return () => document.removeEventListener('keydown', onKey)
  }, [move, open])
}
