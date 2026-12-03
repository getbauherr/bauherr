'use client'
import { useEffect, useRef } from 'react'

const TOP_PX = 96
const BOTTOM_PX = 16

export const chatHeightOf = (viewport: number, top: number): number => viewport - Math.max(top, TOP_PX) - BOTTOM_PX

export function useChatHeight<T extends HTMLElement>() {
  const ref = useRef<T>(null)
  useEffect(() => {
    const aside = ref.current
    if (!aside) return
    const place = () => {
      const height = chatHeightOf(window.innerHeight, aside.getBoundingClientRect().top)
      aside.style.setProperty('--chat-height', `${height}px`)
    }
    place()
    window.addEventListener('scroll', place, { passive: true })
    window.addEventListener('resize', place)
    return () => {
      window.removeEventListener('scroll', place)
      window.removeEventListener('resize', place)
    }
  }, [])
  return ref
}
