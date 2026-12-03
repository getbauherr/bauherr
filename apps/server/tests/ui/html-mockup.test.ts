import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { createElement } from 'react'
import { afterEach, describe, expect, it, mock } from 'bun:test'
import { stubGlobal, unstubAllGlobals } from '../helpers/stubs'
import { ImageGallery } from '../../src/app/(app)/components/ticket/ImageGallery'
import { MOCKUP_SANDBOX_POLICY, sandboxedDoc } from '../../src/app/(app)/components/ticket/mockup-doc'

const PAGE = '<!doctype html><html><body><p>Export</p></body></html>'
const mockup = { id: 4, caption: 'Run page', html: true }
const picture = { id: 5, caption: 'Run page, new' }

const respondWith = (body: string) =>
  stubGlobal('fetch', mock(() => Promise.resolve(new Response(body, { status: 200 }))))

afterEach(() => {
  cleanup()
  unstubAllGlobals()
})

describe('sandboxedDoc', () => {
  it('puts a policy without network access in front of the page', () => {
    const doc = sandboxedDoc(PAGE)
    expect(doc.startsWith('<meta http-equiv="Content-Security-Policy"')).toBe(true)
    expect(MOCKUP_SANDBOX_POLICY).toContain("default-src 'none'")
    expect(MOCKUP_SANDBOX_POLICY).not.toContain('connect-src')
    expect(doc.endsWith(PAGE)).toBe(true)
  })
})

describe('HTML mockup thumbnail', () => {
  it('renders the page in a frame without scripts and no src', async () => {
    respondWith(PAGE)
    render(createElement(ImageGallery, { images: [mockup, picture] }))
    const frame = await screen.findByTitle('Run page')
    expect(frame.getAttribute('sandbox')).toBe('')
    expect(frame.getAttribute('src')).toBeNull()
    expect(frame.getAttribute('srcdoc')).toContain(PAGE)
  })

  it('opens in the modal, steps to the next picture and closes on Escape', async () => {
    respondWith(PAGE)
    render(createElement(ImageGallery, { images: [mockup, picture] }))
    fireEvent.click(screen.getByRole('button', { name: 'Run page' }))
    const dialog = screen.getByRole('dialog')
    expect(within(dialog).getByText('1 of 2')).toBeTruthy()
    await waitFor(() => expect(within(dialog).getByTitle('Run page')).toBeTruthy())
    fireEvent.keyDown(dialog, { key: 'ArrowRight' })
    expect(within(dialog).getByRole('img', { name: 'Run page, new' })).toBeTruthy()
    fireEvent.keyDown(dialog, { key: 'Escape' })
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
  })
})

describe('mockup pins', () => {
  it('posts a comment at the clicked place and closes the modal', async () => {
    respondWith(PAGE)
    const onComment = mock()
    render(createElement(ImageGallery, { images: [mockup], pinning: { pins: [], onComment } }))
    fireEvent.click(screen.getByRole('button', { name: 'Run page' }))
    const dialog = screen.getByRole('dialog')
    fireEvent.click(within(dialog).getByRole('button', { name: 'Comment on the mockup: click a part' }))
    fireEvent.change(within(dialog).getByLabelText('Comment'), { target: { value: ' Which address? ' } })
    fireEvent.click(within(dialog).getByRole('button', { name: 'Send to the factory' }))
    expect(onComment).toHaveBeenCalledTimes(1)
    expect(onComment.mock.calls[0]?.[0]).toMatchObject({ attachment: 4, text: 'Which address?' })
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
  })

  it('has no commenting without pinning', async () => {
    respondWith(PAGE)
    render(createElement(ImageGallery, { images: [mockup] }))
    fireEvent.click(screen.getByRole('button', { name: 'Run page' }))
    expect(within(screen.getByRole('dialog')).queryByRole('button', { name: /Comment on the mockup/ })).toBeNull()
  })
})
