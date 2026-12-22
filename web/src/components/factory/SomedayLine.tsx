import type { SomedayLine as Item } from '@/api/types/pages'

export function SomedayLine({ items }: { items: Item[] }) {
  if (!items.length) return null
  return (
    <p className="small text-muted-foreground">
      {items.map((item, index) => (
        <span key={`${item.product}-${item.repo}`}>
          {index > 0 && ' · '}
          <a href={item.href} className="text-primary underline underline-offset-2">
            Someday: {item.count}
          </a>
          {items.length > 1 && <span className="mono"> {item.repo}</span>}
        </span>
      ))}
    </p>
  )
}
