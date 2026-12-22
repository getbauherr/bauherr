'use client'
import Link from '@/components/Link'
import { useNavigate } from 'react-router'
import { SlidersHorizontal } from 'lucide-react'
import { cn } from '@/lib/utils'
import { Badge } from '../ui/badge'
import { Button } from '../ui/button'
import { Popover, PopoverContent, PopoverTrigger } from '../ui/popover'
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '../ui/select'

export type FilterOption = { key: string; label: string; count?: number; href: string; active: boolean }
export type ProductOption = { value: string; label: string; href: string }

type Props = { options: FilterOption[]; products: ProductOption[]; product: string; activeCount: number }

const OPTION = 'inline-flex no-underline h-8 items-center gap-1.5 rounded-md border border-border px-2.5 text-sm'

export function FilterPopover({ options, products, product, activeCount }: Props) {
  const navigate = useNavigate()
  return (
    <Popover>
      <PopoverTrigger asChild>
        <Button variant="outline">
          <SlidersHorizontal />
          Filter
          {activeCount > 0 && <Badge variant="accent">{activeCount}</Badge>}
        </Button>
      </PopoverTrigger>
      <PopoverContent align="end" className="grid w-80 gap-3">
        <nav aria-label="Filter tickets" className="flex flex-wrap gap-2">
          {options.map((option) => (
            <Link
              key={option.key}
              href={option.href}
              scroll={false}
              aria-current={option.active ? 'true' : undefined}
              className={cn(OPTION, option.active && 'border-primary bg-accent text-primary')}
            >
              {option.label}
              {option.count !== undefined && <span className="mono text-muted-foreground">{option.count}</span>}
            </Link>
          ))}
        </nav>
        {products.length > 0 && (
          <div className="grid gap-1.5">
            <span className="small text-muted-foreground">Product</span>
            <Select
              value={product}
              onValueChange={(value) => {
                const target = products.find((entry) => entry.value === value)
                if (target) void navigate(target.href, { preventScrollReset: true })
              }}
            >
              <SelectTrigger aria-label="Product">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {products.map((entry) => (
                  <SelectItem key={entry.value} value={entry.value}>{entry.label}</SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>
        )}
      </PopoverContent>
    </Popover>
  )
}
