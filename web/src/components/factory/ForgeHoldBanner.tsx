'use client'
import { useRevalidator } from 'react-router'
import { useEffect, useState } from 'react'
import { Alert, AlertDescription } from '../ui/alert'
import type { ForgeHold } from '@/api/types/pages'

export type HoldView = ForgeHold

export function ForgeHoldBanner({ holds }: { holds: HoldView[] }) {
  const { revalidate } = useRevalidator()
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    const ends = holds.map((hold) => Date.parse(hold.until)).filter((end) => end > Date.now())
    if (ends.length === 0) return
    const timer = setTimeout(() => {
      setNow(Date.now())
      void revalidate()
    }, Math.min(...ends) - Date.now())
    return () => clearTimeout(timer)
  }, [holds, revalidate])
  return holds
    .filter((hold) => Date.parse(hold.until) > now)
    .map((hold) => (
      <Alert key={hold.message} className="border-warn">
        <AlertDescription>{hold.message}</AlertDescription>
      </Alert>
    ))
}
