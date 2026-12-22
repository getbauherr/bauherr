import type { ReactNode } from 'react'
import { NotFound } from '@/api/client'
import { useMe } from '@/lib/shell-context'

export function AdminOnly({ children }: { children: ReactNode }) {
  if (!useMe().admin) throw new NotFound()
  return children
}
