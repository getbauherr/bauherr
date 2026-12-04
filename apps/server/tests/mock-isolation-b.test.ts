import { expect, it } from 'bun:test'
import { probe } from './helpers/mock-probe'

it('sees the real module although another file mocked it', () => {
  expect(probe()).toBe('real')
})
