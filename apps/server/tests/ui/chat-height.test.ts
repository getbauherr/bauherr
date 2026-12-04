import { describe, expect, it } from 'bun:test'
import { chatHeightOf } from '../../src/app/(app)/components/ticket/use-chat-height'

describe('chatHeightOf', () => {
  it('fills the window below the column while it has not reached the top yet', () => {
    expect(chatHeightOf(900, 280)).toBe(604)
  })

  it('fills the window below the header once the column sticks', () => {
    expect(chatHeightOf(900, 40)).toBe(788)
    expect(chatHeightOf(900, 96)).toBe(788)
  })
})
