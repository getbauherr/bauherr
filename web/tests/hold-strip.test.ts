import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { describe, expect, it } from 'bun:test'
import { HoldStrip } from '@/components/factory/HoldStrip'

describe('HoldStrip', () => {
  it('renders nothing without holds', () => {
    expect(renderToStaticMarkup(createElement(HoldStrip, { holds: [] }))).toBe('')
  })

  it('leaves the missing session to the bar above the app', () => {
    const hold = { kind: 'no-agent-connected' as const, role: 'builder', queued: 2, byStage: [] }
    expect(renderToStaticMarkup(createElement(HoldStrip, { holds: [hold] }))).toBe('')
  })

  it('names the idle Runner in text', () => {
    const html = renderToStaticMarkup(createElement(HoldStrip, { holds: [{ kind: 'runner-idle', queued: 1 }] }))
    expect(html).toContain('The Runner has not picked up a run for 10 minutes: 1 run waits.')
  })
})
