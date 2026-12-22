import Link from '@/components/Link'
import { RELATION_FILTERS, RELATION_LABELS, type BoardView, type RelationFilter } from '../../lib/board-relations'
import { filterHref, SHOW_LABELS, SHOWS, type Show } from '../../lib/factory'
import { X } from '../icons'
import { FilterPopover, type FilterOption } from './FilterPopover'

type Props = {
  show: Show
  product?: number | undefined
  counts: Record<Show, number>
  products: { id: number; name: string }[]
  view: BoardView
  relationCounts: Record<RelationFilter, number>
}

const ALL = 'all'

export function FilterButton({ show, product, counts, products, view, relationCounts }: Props) {
  const options: FilterOption[] = [
    ...SHOWS.map((value) => ({
      key: value,
      label: SHOW_LABELS[value],
      count: counts[value],
      href: filterHref(value, product, view),
      active: value === show,
    })),
    ...RELATION_FILTERS.map((value) => ({
      key: value,
      label: RELATION_LABELS[value],
      count: relationCounts[value],
      href: filterHref(show, product, { ...view, relation: view.relation === value ? undefined : value }),
      active: view.relation === value,
    })),
    {
      key: 'group',
      label: 'Group by parent',
      href: filterHref(show, product, { ...view, group: !view.group }),
      active: view.group,
    },
  ]
  const choices = [
    { value: ALL, label: 'All', href: filterHref(show, undefined, view) },
    ...products.map((entry) => ({
      value: String(entry.id),
      label: entry.name,
      href: filterHref(show, entry.id, view),
    })),
  ]
  const flags = [show !== 'all', view.relation !== undefined, view.group, product !== undefined]
  const activeCount = flags.filter(Boolean).length
  return (
    <FilterPopover
      options={options}
      products={products.length > 1 ? choices : []}
      product={product === undefined ? ALL : String(product)}
      activeCount={activeCount}
    />
  )
}

type Chip = { key: string; label: string; href: string }

export function FilterChips({ show, product, products, view }: Omit<Props, 'counts' | 'relationCounts'>) {
  const chips: Chip[] = []
  if (show !== 'all') chips.push({ key: 'show', label: SHOW_LABELS[show], href: filterHref('all', product, view) })
  if (view.relation) {
    const href = filterHref(show, product, { ...view, relation: undefined })
    chips.push({ key: 'relation', label: RELATION_LABELS[view.relation], href })
  }
  if (view.group) {
    const href = filterHref(show, product, { ...view, group: false })
    chips.push({ key: 'group', label: 'Grouped by parent', href })
  }
  const named = products.find((entry) => entry.id === product)
  if (named) chips.push({ key: 'product', label: named.name, href: filterHref(show, undefined, view) })
  if (!chips.length) return null
  return (
    <ul aria-label="Active filters" className="m-0 flex list-none flex-wrap gap-2 p-0">
      {chips.map((chip) => (
        <li key={chip.key}>
          <Link
            href={chip.href}
            scroll={false}
            aria-label={`Remove filter ${chip.label}`}
            className="small inline-flex h-7 items-center gap-1 rounded-full bg-accent px-2.5 font-medium text-primary"
          >
            {chip.label}
            <X className="size-3" />
          </Link>
        </li>
      ))}
    </ul>
  )
}
