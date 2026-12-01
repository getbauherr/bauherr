import { act, cleanup, render, screen } from '@testing-library/react'
import { createElement } from 'react'
import { afterEach, beforeEach, describe, expect, it, jest, mock } from 'bun:test'
import { ForgeHoldBanner } from '../../src/app/(app)/components/factory/ForgeHoldBanner'

const refresh = mock()
void mock.module('next/navigation', () => ({ useRouter: () => ({ refresh }) }))

const START = new Date('2026-11-27T10:00:00Z')
const hold = { message: 'GitHub limit reached, resumes at 10:10 UTC', until: '2026-11-27T10:10:00.000Z' }

beforeEach(() => {
  jest.useFakeTimers()
  jest.setSystemTime(START)
  refresh.mockClear()
})
afterEach(() => {
  cleanup()
  jest.useRealTimers()
})

describe('the forge hold banner', () => {
  it('goes away by itself when the hold ends and refreshes the page once', () => {
    render(createElement(ForgeHoldBanner, { holds: [hold] }))
    expect(screen.queryByText(hold.message)).not.toBeNull()
    act(() => void jest.advanceTimersByTime(9 * 60_000))
    expect(screen.queryByText(hold.message)).not.toBeNull()
    act(() => void jest.advanceTimersByTime(60_000))
    expect(screen.queryByText(hold.message)).toBeNull()
    expect(refresh).toHaveBeenCalledTimes(1)
  })

  it('does not show a hold that already ended', () => {
    jest.setSystemTime(new Date('2026-11-27T10:20:00Z'))
    render(createElement(ForgeHoldBanner, { holds: [hold] }))
    expect(screen.queryByText(hold.message)).toBeNull()
  })
})
