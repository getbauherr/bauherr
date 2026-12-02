'use client'
import { useState, type MouseEvent } from 'react'
import type { PinView } from '../../../../core/refine/view'
import { Button } from '../ui/button'
import { Textarea } from '../ui/textarea'
import { HtmlStage } from './HtmlStage'
import type { ImageRef } from './image-ref'

export type PinComment = { attachment: number; x: number; y: number; text: string }

export type Pinning = { pins: PinView[]; onComment: (input: PinComment) => void }

type Draft = { x: number; y: number }

const STAGE_BOX = 'border-border relative w-full max-w-5xl overflow-hidden rounded-md border'
const PIN = [
  'bg-primary text-primary-foreground pointer-events-none absolute z-10 flex size-6 items-center',
  'justify-center rounded-full text-xs -translate-x-1/2 -translate-y-1/2',
].join(' ')

const PERCENT = 100

const clamp = (value: number): number => Math.min(PERCENT, Math.max(0, value))

const percentOf = (event: MouseEvent<HTMLElement>): Draft => {
  const box = event.currentTarget.getBoundingClientRect()
  const at = (value: number, size: number) => Math.round(clamp((value / size) * PERCENT) * 10) / 10
  return { x: at(event.clientX - box.left, box.width), y: at(event.clientY - box.top, box.height) }
}

function CommentBox({ image, draft, onSend, onCancel }: {
  image: ImageRef
  draft: Draft
  onSend: Pinning['onComment']
  onCancel: () => void
}) {
  const [text, setText] = useState('')
  return (
    <div
      className="bg-card border-border absolute z-10 grid w-64 gap-2 rounded-lg border p-3 shadow-md"
      style={{ left: `min(${draft.x}%, calc(100% - 17rem))`, top: `min(${draft.y}%, calc(100% - 9rem))` }}
    >
      <span className="mono text-muted-foreground">Comment on this part of the mockup</span>
      <Textarea
        aria-label="Comment"
        placeholder="What should change here?"
        rows={2}
        value={text}
        onChange={(event) => setText(event.target.value)}
      />
      <div className="flex gap-2">
        <Button
          size="sm"
          disabled={text.trim() === ''}
          onClick={() => onSend({ attachment: image.id, x: draft.x, y: draft.y, text: text.trim() })}
        >
          Send to the factory
        </Button>
        <Button size="sm" variant="ghost" onClick={onCancel}>
          Cancel
        </Button>
      </div>
    </div>
  )
}

export function PinnableStage({ image, pinning }: { image: ImageRef; pinning: Pinning }) {
  const [draft, setDraft] = useState<Draft | null>(null)
  return (
    <HtmlStage image={image} className={STAGE_BOX}>
      <Button
        type="button"
        variant="ghost"
        aria-label="Comment on the mockup: click a part"
        className="absolute inset-0 size-full cursor-crosshair rounded-none hover:bg-primary/5"
        onClick={(event) => setDraft(percentOf(event))}
      />
      {pinning.pins.map((pin) => (
        <span
          key={pin.n}
          title={pin.text}
          className={PIN}
          style={{ left: `${pin.x}%`, top: `${pin.y}%` }}
        >
          {pin.n}
        </span>
      ))}
      {draft && (
        <CommentBox
          image={image}
          draft={draft}
          onSend={(input) => {
            setDraft(null)
            pinning.onComment(input)
          }}
          onCancel={() => setDraft(null)}
        />
      )}
    </HtmlStage>
  )
}
