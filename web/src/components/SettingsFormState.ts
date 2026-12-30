import { createContext, useContext } from 'react'
import type { FormState } from '@/api/types/results'

export const FormStateContext = createContext<FormState>({})

export const useFieldError = (name: string): string | undefined => useContext(FormStateContext).fields?.[name]
