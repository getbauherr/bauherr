import { type NoteItem } from './notes'

export type StoredNotes = { items: NoteItem[]; internal: number; generatedAt: string }
