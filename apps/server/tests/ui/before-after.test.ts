import { cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { createElement } from 'react'
import { afterEach, describe, expect, it } from 'bun:test'
import { BeforeAfter, missingOf } from '../../src/app/(app)/components/ticket/BeforeAfter'
import type { ScreenPair } from '../../src/core/views/ticket'

const shot = (id: number, kind: 'before' | 'after') => ({ id, kind, screen: 'List', width: 1280, sha: 'h1' })
const mockup = { id: 9, caption: 'List (wide)', screen: 'List', bytes: 2, html: false }
const pair = (extra: Partial<ScreenPair> = {}): ScreenPair => ({
  screen: 'List',
  width: 1280,
  before: shot(1, 'before'),
  after: shot(2, 'after'),
  mockup,
  ...extra,
})

afterEach(cleanup)

describe('BeforeAfter', () => {
  it('shows nothing without pairs', () => {
    const { container } = render(createElement(BeforeAfter, { pairs: [] }))
    expect(container.textContent).toBe('')
  })

  it('shows before, after and plan as thumbnails of equal height side by side', () => {
    render(createElement(BeforeAfter, { pairs: [pair()] }))
    const heights = screen.getAllByRole('img').map((img) => /\bh-28\b/.test(img.className))
    expect(heights).toEqual([true, true, true])
    expect(screen.getAllByRole('img').map((img) => img.getAttribute('src'))).toEqual([
      '/api/attachments/1',
      '/api/attachments/2',
      '/api/attachments/9',
    ])
  })

  it('opens the viewer on the clicked picture with before, after and plan in order', () => {
    render(createElement(BeforeAfter, { pairs: [pair()] }))
    fireEvent.click(screen.getByRole('button', { name: 'After: List, 1280 px' }))
    const dialog = screen.getByRole('dialog')
    expect(within(dialog).getByText('2 of 3')).toBeTruthy()
    fireEvent.keyDown(dialog, { key: 'ArrowRight' })
    expect(within(dialog).getByText('3 of 3')).toBeTruthy()
    expect(within(dialog).getByRole('img', { name: 'Plan: List' })).toBeTruthy()
  })

  it('says what is missing', () => {
    render(createElement(BeforeAfter, { pairs: [pair({ after: null })] }))
    expect(screen.getByText('Missing: the after picture.')).toBeTruthy()
    expect(missingOf(pair({ before: null, after: null }))).toBe('Missing: a before and an after picture.')
    expect(missingOf(pair({ before: null }))).toBe('Missing: the before picture.')
    expect(missingOf(pair())).toBeNull()
  })
})

describe('BeforeAfter with a live HTML mockup', () => {
  it('has no plan picture', () => {
    render(createElement(BeforeAfter, { pairs: [pair({ mockup: { ...mockup, html: true } })] }))
    expect(screen.queryByRole('img', { name: 'Plan: List' })).toBeNull()
  })
})
