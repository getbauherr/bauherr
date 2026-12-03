import type { loadFactory } from '../../lib/factory'
import type { BoardView } from '../../lib/board-relations'
import { countShows, type Show } from '../../lib/factory'
import { EmptyState } from '../EmptyState'
import { FactoryBoard } from './FactoryBoard'
import Link from 'next/link'
import { Button } from '../ui/button'
import { FilterButton, FilterChips } from './FilterRow'
import { HoldStrip } from './HoldStrip'
import { SomedayLine } from './SomedayLine'

type Factory = Promise<Awaited<ReturnType<typeof loadFactory>>>
type Props = { factory: Factory; show: Show; product: number | undefined; boardView: BoardView }

const PRODUCTS = { href: '/settings/products', label: 'Open Products settings' }

const plural = (n: number, word: string): string => `${n} ${word}${n === 1 ? '' : 's'}`

export async function FactoryCapacity({ factory }: { factory: Factory }) {
  const { builders, reviewers, slots, busy } = (await factory).capacity
  return (
    <p className="small m-0 text-muted-foreground">
      {plural(builders, 'builder')} · {plural(reviewers, 'reviewer')} connected · {busy} of {slots} slots busy
    </p>
  )
}

export async function FactoryActions({ factory, show, product, boardView }: Props) {
  const view = await factory
  return (
    <div className="flex items-center gap-2">
      <FilterButton
        show={show}
        product={product}
        counts={countShows(view.parkedAndHeld, view.stats)}
        products={view.products}
        view={boardView}
        relationCounts={view.relations}
      />
      <Button asChild>
        <Link href="/requests/new">New request</Link>
      </Button>
    </div>
  )
}

export async function FactoryBody({ factory, show, product, boardView }: Props) {
  const view = await factory
  if (!view.products.length) {
    return <EmptyState text="No project is connected to the lean core yet." action={PRODUCTS} />
  }
  const { stats } = view
  return (
    <>
      <FilterChips show={show} product={product} products={view.products} view={boardView} />
      <HoldStrip holds={view.held} />
      <SomedayLine items={view.someday} />
      <FactoryBoard
        lanes={view.lanes}
        parents={view.parents}
        stats={stats}
        show={show}
        view={boardView}
        product={product}
      />
    </>
  )
}
