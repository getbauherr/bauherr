import { api } from '../client'
import { navigateTo, revalidate } from '../navigate'
import type {
  NoteAddRequest,
  NoteEditRequest,
  NoteRef,
  ReleaseAnswerRequest,
  ReleaseStartRequest,
} from '../types/requests'
import type { ActionResult } from '../types/results'

const textOf = (form: FormData, key: string): string => String(form.get(key) ?? '')

const edit = (form: FormData) => ({
  title: textOf(form, 'title'),
  text: textOf(form, 'text'),
  area: textOf(form, 'area'),
})

const change = async (form: FormData, path: string, body?: unknown): Promise<void> => {
  const { error } = await api.post<ActionResult>(`/api/releases/${textOf(form, 'product')}/${path}`, body)
  if (error) throw new Error(error)
  await revalidate()
}

export async function writeNotesAction(form: FormData): Promise<void> {
  await change(form, 'notes/write')
}

export async function editNoteAction(form: FormData): Promise<void> {
  const body: NoteEditRequest = { item: textOf(form, 'item'), ...edit(form) }
  await change(form, 'notes/edit', body)
}

export async function addNoteAction(form: FormData): Promise<void> {
  const body: NoteAddRequest = { kind: textOf(form, 'kind'), ...edit(form) }
  await change(form, 'notes/add', body)
}

export async function removeNoteAction(form: FormData): Promise<void> {
  const body: NoteRef = { item: textOf(form, 'item') }
  await change(form, 'notes/remove', body)
}

export async function releaseAction(form: FormData): Promise<void> {
  const product = textOf(form, 'product')
  const body: ReleaseStartRequest = { version: textOf(form, 'version').trim() }
  const { error } = await api.post<ActionResult>(`/api/releases/${product}/start`, body)
  if (error) return navigateTo(`/releases?product=${product}&refused=${encodeURIComponent(error)}`)
  await revalidate()
}

export async function answerReleaseAction(form: FormData): Promise<void> {
  const body: ReleaseAnswerRequest = { run: textOf(form, 'run'), option: textOf(form, 'option') }
  await change(form, 'answer', body)
}
