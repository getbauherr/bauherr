import type { ReactNode } from 'react'
import { NotFound } from '@/api/client'
import { useMe } from '@/lib/shell-context'

export function BauherrOnly({ children }: { children: ReactNode }) {
  if (useMe().productOwner) throw new NotFound()
  return children
}
