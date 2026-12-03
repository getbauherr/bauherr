'use client'
import { useEffect, useRef, useState, type ReactNode, type RefObject } from 'react'
import { sandboxedDoc } from './mockup-doc'
import type { ImageRef } from './image-ref'
import { useHtml } from './use-html'

export const STAGE = { width: 1280, height: 720 } as const

const useScale = (): [RefObject<HTMLDivElement | null>, number] => {
  const box = useRef<HTMLDivElement | null>(null)
  const [scale, setScale] = useState(1)
  useEffect(() => {
    const element = box.current
    if (!element || typeof ResizeObserver === 'undefined') return
    const watch = new ResizeObserver(() => setScale(element.clientWidth / STAGE.width))
    watch.observe(element)
    setScale(element.clientWidth / STAGE.width)
    return () => watch.disconnect()
  }, [])
  return [box, scale]
}

type Props = { image: ImageRef; className: string; children?: ReactNode }

export function HtmlStage({ image, className, children }: Props) {
  const [box, scale] = useScale()
  const html = useHtml(image)
  return (
    <div ref={box} className={className} style={{ aspectRatio: `${STAGE.width} / ${STAGE.height}` }}>
      {html.state === 'ready' && (
        <iframe
          title={image.caption}
          sandbox=""
          srcDoc={sandboxedDoc(html.html)}
          tabIndex={-1}
          className="pointer-events-none absolute top-0 left-0 block max-w-none border-0 bg-white"
          style={{ ...STAGE, transform: `scale(${scale})`, transformOrigin: 'top left' }}
        />
      )}
      {html.state === 'failed' && <span className="small text-muted-foreground p-2">Mockup not available.</span>}
      {children}
    </div>
  )
}
