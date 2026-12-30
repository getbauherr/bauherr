'use client'
import { createContext } from 'react'

export const DroppedRelationsContext = createContext<(index: number) => void>(() => undefined)
