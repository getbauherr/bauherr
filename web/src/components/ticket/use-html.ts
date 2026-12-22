'use client'
import { useEffect, useState } from 'react'
import { sourceOf, type ImageRef } from './image-ref'

export type Html = { state: 'loading' } | { state: 'failed' } | { state: 'ready'; html: string }

export const useHtml = (image: ImageRef): Html => {
  const [html, setHtml] = useState<Html>({ state: 'loading' })
  useEffect(() => {
    let current = true
    setHtml({ state: 'loading' })
    fetch(sourceOf(image))
      .then((response) => (response.ok ? response.text() : Promise.reject(new Error('not ok'))))
      .then((text) => current && setHtml({ state: 'ready', html: text }))
      .catch(() => current && setHtml({ state: 'failed' }))
    return () => {
      current = false
    }
  }, [image])
  return html
}
