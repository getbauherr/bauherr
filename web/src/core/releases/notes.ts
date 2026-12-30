import { z } from 'zod'
import { isArea } from './notes-areas'
export type { NoteItem } from '@/api/generated/NoteItem'

export const noteItemSchema = z.object({
  id: z.string().min(1),
  kind: z.enum(['new', 'fixed']),
  area: z.string().refine(isArea),
  title: z.string().nullable(),
  text: z.string().min(1),
  tickets: z.array(z.number().int()),
  edited: z.boolean(),
  added: z.boolean(),
  removed: z.boolean(),
})
