import type { TouchEvent } from 'react'
import { sourceOf, type ImageRef } from './image-ref'
import { Button } from '../ui/button'
import { HtmlStage } from './HtmlStage'
import { PinnableStage, type Pinning } from './PinnableStage'

const STAGE_BOX = 'border-border relative w-full max-w-5xl overflow-hidden rounded-md border'
const FIT = 'block max-h-full max-w-full object-contain'
const NATURAL = 'block max-w-none'
const FIT_BUTTON = 'flex h-full w-full items-center justify-center rounded-none p-0 hover:bg-transparent'
const NATURAL_BUTTON = 'm-auto flex h-auto rounded-none p-0 hover:bg-transparent'

type Props = {
  image: ImageRef
  natural: boolean
  onToggle: () => void
  onTouchStart: (event: TouchEvent) => void
  onTouchEnd: (event: TouchEvent) => void
  pinning?: Pinning | undefined
}

function HtmlPicture({ image, pinning }: { image: ImageRef; pinning: Pinning | undefined }) {
  return (
    <div className="m-auto flex w-full justify-center p-4">
      {pinning ? (
        <PinnableStage image={image} pinning={pinning} />
      ) : (
        <HtmlStage image={image} className={STAGE_BOX} />
      )}
    </div>
  )
}

export function ViewerPicture({ image, natural, onToggle, onTouchStart, onTouchEnd, pinning }: Props) {
  if (image.html) {
    return (
      <div className="flex overflow-auto bg-secondary">
        <HtmlPicture image={image} pinning={pinning} />
      </div>
    )
  }
  return (
    <div className="flex overflow-auto bg-secondary" onTouchStart={onTouchStart} onTouchEnd={onTouchEnd}>
      <Button
        type="button"
        variant="ghost"
        tabIndex={-1}
        className={natural ? NATURAL_BUTTON : FIT_BUTTON}
        onClick={onToggle}
      >
        <img src={sourceOf(image)} alt={image.caption} className={natural ? NATURAL : FIT} />
      </Button>
    </div>
  )
}
