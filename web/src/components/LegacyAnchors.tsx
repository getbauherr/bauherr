'use client'
import { useNavigate } from 'react-router'
import { useEffect } from 'react'

const MOVED: Record<string, string> = { tiers: '/settings/models#tiers', health: '/settings/health' }

export function LegacyAnchors() {
  const navigate = useNavigate()
  useEffect(() => {
    const to = MOVED[location.hash.slice(1)]
    if (to) void navigate(to, { replace: true })
  }, [navigate])
  return null
}
