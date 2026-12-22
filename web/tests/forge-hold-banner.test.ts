import { act, cleanup, render, screen } from '@testing-library/react'
import { createElement } from 'react'
import { afterEach, beforeEach, describe, expect, it, jest, mock } from 'bun:test'
import { RouterProvider } from 'react-router'
import { ForgeHoldBanner } from '@/components/factory/ForgeHoldBanner'
import { routerOf } from './helpers/router'

const refresh = mock(async () => {})

const show = () => {
  const router = routerOf(createElement(ForgeHoldBanner, { holds: [hold] }))
  router.revalidate = refresh
  render(createElement(RouterProvider, { router }))
}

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
    show()
    expect(screen.queryByText(hold.message)).not.toBeNull()
    act(() => void jest.advanceTimersByTime(9 * 60_000))
    expect(screen.queryByText(hold.message)).not.toBeNull()
    act(() => void jest.advanceTimersByTime(60_000))
    expect(screen.queryByText(hold.message)).toBeNull()
    expect(refresh).toHaveBeenCalledTimes(1)
  })

  it('does not show a hold that already ended', () => {
    jest.setSystemTime(new Date('2026-11-27T10:20:00Z'))
    show()
    expect(screen.queryByText(hold.message)).toBeNull()
  })
})
