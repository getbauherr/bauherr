'use client'
import { useEffect, useRef } from 'react'

const TOP_PX = 96
const BOTTOM_PX = 16

export const chatTopOf = (viewport: number, height: number): number => Math.min(TOP_PX, viewport - height - BOTTOM_PX)

export function useChatTop<T extends HTMLElement>() {
  const ref = useRef<T>(null)
  useEffect(() => {
    const aside = ref.current
    if (!aside) return
    const place = () => aside.style.setProperty('--chat-top', `${chatTopOf(window.innerHeight, aside.offsetHeight)}px`)
    place()
    const observer = new ResizeObserver(place)
    observer.observe(aside)
    window.addEventListener('resize', place)
    return () => {
      observer.disconnect()
      window.removeEventListener('resize', place)
    }
  }, [])
  return ref
}
