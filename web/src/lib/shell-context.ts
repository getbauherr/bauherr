import { createContext, useContext } from 'react'
import type { Me } from '@/api/types/pages'
import type { TicketRefs } from '@/core/views/refs'

export const NO_REFS: TicketRefs = { byId: {}, byMention: {} }

export const MeContext = createContext<Me | null>(null)
export const TicketRefsContext = createContext<TicketRefs>(NO_REFS)

export const useMe = (): Me => {
  const me = useContext(MeContext)
  if (!me) throw new Error('useMe needs the shell')
  return me
}

export const usePublicUrl = (): string => useContext(MeContext)?.publicUrl ?? window.location.origin

export const useTicketRefs = (): TicketRefs => useContext(TicketRefsContext)
