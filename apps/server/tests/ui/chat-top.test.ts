import { describe, expect, it } from 'bun:test'
import { chatTopOf } from '../../src/app/(app)/components/ticket/use-chat-top'

describe('chatTopOf', () => {
  it('pins a short chat below the header', () => {
    expect(chatTopOf(900, 600)).toBe(96)
  })

  it('pins a tall chat by its bottom so the last card and composer stay reachable', () => {
    expect(chatTopOf(900, 1400)).toBe(-516)
  })
})
