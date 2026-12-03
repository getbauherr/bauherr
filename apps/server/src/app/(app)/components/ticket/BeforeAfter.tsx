'use client'
import type { ScreenPair } from '../../../../core/views/ticket'
import { ImageGallery } from './ImageGallery'
import type { ImageRef } from './image-ref'

const pictureOf = (label: string, pair: ScreenPair, id: number | undefined): ImageRef[] =>
  id === undefined ? [] : [{ id, caption: `${label}: ${pair.screen}, ${pair.width} px` }]

export const missingOf = (pair: ScreenPair): string | null => {
  if (pair.before && pair.after) return null
  if (!pair.before && !pair.after) return 'Missing: a before and an after picture.'
  return pair.before ? 'Missing: the after picture.' : 'Missing: the before picture.'
}

const planOf = (pair: ScreenPair): ImageRef[] =>
  pair.mockup.html ? [] : [{ id: pair.mockup.id, caption: `Plan: ${pair.screen}` }]

function PairBlock({ pair }: { pair: ScreenPair }) {
  const pictures = [
    ...pictureOf('Before', pair, pair.before?.id),
    ...pictureOf('After', pair, pair.after?.id),
    ...planOf(pair),
  ]
  const missing = missingOf(pair)
  return (
    <div className="grid gap-2">
      <h3 className="m-0 font-semibold">
        {pair.screen}
        {` · ${pair.width} px`}
      </h3>
      <ImageGallery images={pictures} captions />
      {missing && <p className="small m-0 text-muted-foreground">{missing}</p>}
    </div>
  )
}

export function BeforeAfter({ pairs }: { pairs: ScreenPair[] }) {
  if (pairs.length === 0) return null
  return (
    <div className="grid gap-4">
      {pairs.map((pair) => (
        <PairBlock key={`${pair.screen}-${pair.width}`} pair={pair} />
      ))}
    </div>
  )
}
