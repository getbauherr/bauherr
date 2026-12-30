'use client'
import { useRef, useState } from 'react'
import { sourceOf, type ImageRef } from './image-ref'
import { HtmlStage } from './HtmlStage'
import { ImageViewer } from './ImageViewer'
import type { Pinning } from './PinnableStage'
import { Button } from '../ui/button'

const TRIGGER = 'block h-auto w-fit rounded-md border border-border p-0 hover:bg-transparent'
const THUMB = 'block h-28 w-auto max-w-64 rounded-md object-cover object-top'
const HTML_THUMB = 'relative h-28 w-[199px] overflow-hidden rounded-md bg-white'

type Props = { images: ImageRef[]; captions?: boolean; pinning?: Pinning | undefined }

function Thumb({ image }: { image: ImageRef }) {
  if (image.html) return <HtmlStage image={image} className={HTML_THUMB} />
  return <img src={sourceOf(image)} alt={image.caption} className={THUMB} />
}

export function ImageGallery({ images, captions = false, pinning }: Props) {
  const [shown, setShown] = useState<number | null>(null)
  const opener = useRef<HTMLButtonElement | null>(null)
  if (images.length === 0) return null
  return (
    <>
      <ul className="m-0 flex list-none flex-wrap items-start gap-3 p-0">
        {images.map((image, index) => (
          <li key={image.id} className="grid max-w-64 gap-1">
            <Button
              type="button"
              variant="ghost"
              aria-label={image.caption}
              className={TRIGGER}
              onClick={(event) => {
                opener.current = event.currentTarget
                setShown(index)
              }}
            >
              <Thumb image={image} />
            </Button>
            {captions && <span className="small text-muted-foreground">{image.caption}</span>}
          </li>
        ))}
      </ul>
      <ImageViewer images={images} shown={shown} onShow={setShown} opener={opener} pinning={pinning} />
    </>
  )
}
