import type { AssignableWorkspace, PersonRow } from '@/api/types/pages'

export type Person = PersonRow
export type Assignable = AssignableWorkspace[]
export type WorkspaceItem = { id: number; label: string }
