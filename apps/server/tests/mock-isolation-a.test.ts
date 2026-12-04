import { expect, it, mock } from 'bun:test'

void mock.module('./helpers/mock-probe', () => ({ probe: () => 'mocked' }))

it('sees the mocked module in the file that mocks it', async () => {
  const { probe } = await import('./helpers/mock-probe')
  expect(probe()).toBe('mocked')
})
