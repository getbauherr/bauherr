import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { describe, expect, it } from 'bun:test'
import { ConnectBar } from '@/components/connect/ConnectBar'
import { inRouter } from './helpers/router'

const hold = (role: string, queued: number, byStage: { stage: 'brief' | 'build'; queued: number }[]) => ({
  kind: 'no-agent-connected' as const,
  role,
  queued,
  byStage,
})

const render = (holds: ReturnType<typeof hold>[]) => renderToStaticMarkup(inRouter(createElement(ConnectBar, { holds })))

describe('the bar for a missing session', () => {
  it('renders nothing when every role has a session', () => {
    expect(render([])).toBe('')
  })

  it('says per role what waits and offers the prompt and the first-time link', () => {
    const html = render([
      hold('builder', 2, [
        { stage: 'brief', queued: 1 },
        { stage: 'build', queued: 1 },
      ]),
      hold('verifier', 1, [{ stage: 'build', queued: 1 }]),
    ])
    expect(html).toContain('No builder is connected: 2 runs wait (Brief 1, Build 1).')
    expect(html).toContain('No verifier is connected: 1 run waits (Build 1).')
    expect(html).toContain('Copy prompt for builder')
    expect(html).toContain('Copy prompt for verifier')
    expect(html.match(/href="\/settings\/api-key"/g)).toHaveLength(2)
  })
})
