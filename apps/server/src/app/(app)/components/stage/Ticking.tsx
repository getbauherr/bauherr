'use client'
import { useEffect, useState } from 'react'

const wordOf = (seconds: number): string => (seconds < 60 ? `${seconds} s` : `${Math.floor(seconds / 60)} min`)

export function Ticking({ since, now }: { since: string; now: string }) {
  const [seconds, setSeconds] = useState(() => Math.max(0, Math.floor((Date.parse(now) - Date.parse(since)) / 1000)))
  useEffect(() => {
    setSeconds(Math.max(0, Math.floor((Date.parse(now) - Date.parse(since)) / 1000)))
    const timer = setInterval(() => setSeconds((value) => value + 1), 1000)
    return () => clearInterval(timer)
  }, [since, now])
  return <>last sign of life {wordOf(seconds)} ago</>
}
