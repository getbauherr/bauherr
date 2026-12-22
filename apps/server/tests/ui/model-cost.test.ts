import { cleanup, render, screen, within } from '@testing-library/react'
import { createElement } from 'react'
import { afterEach, describe, expect, it } from 'bun:test'
import { ModelCostTable, ModelKpis } from '../../src/app/(app)/components/insights/ModelCost'
import { gatewayAnalyticsUrl } from '../../src/app/(app)/lib/gateway-ui'
import type { ModelCostView } from '../../src/core/views/model-cost-view'

afterEach(cleanup)

const empty: ModelCostView = {
  rows: [],
  total: 0,
  accepted: 0,
  perAccepted: null,
  requests: 0,
  unpricedRequests: 0,
  hasUnpriced: false,
  failedShare: null,
  top: null,
}
const filled: ModelCostView = {
  rows: [
    {
      key: '/claude-opus-5-5',
      model: 'claude-opus-5-5',
      provider: 'subscription',
      connection: null,
      runs: 3,
      requests: 40,
      failed: 4,
      failedShare: 0.1,
      cost: 4,
      unpriced: false,
      unpricedRequests: 0,
      perAccepted: 2,
      series: [0, 1, 2],
      share: 4 / 7,
    },
    {
      key: 'or/greenpt-large',
      model: 'greenpt-large',
      provider: 'greenpt',
      connection: 'GreenPT',
      runs: 1,
      requests: 2,
      failed: 0,
      failedShare: 0,
      cost: null,
      unpriced: true,
      unpricedRequests: 2,
      perAccepted: null,
      series: [0, 0, 0],
      share: null,
    },
  ],
  total: 4,
  accepted: 2,
  perAccepted: 2,
  requests: 42,
  unpricedRequests: 2,
  hasUnpriced: true,
  failedShare: 4 / 42,
  top: { model: 'claude-opus-5-5', cost: 4, share: 4 / 7 },
}
const table = (models: ModelCostView, analyticsUrl: string | null) =>
  render(createElement(ModelCostTable, { models, days: 30, analyticsUrl }))

describe('the gateway analytics link', () => {
  it('shows when GATEWAY_UI_URL is set', () => {
    table(filled, gatewayAnalyticsUrl('http://127.0.0.1:15000/ui/'))
    const link = screen.getByRole('link', { name: /gateway analytics/i })
    expect(link.getAttribute('href')).toBe('http://127.0.0.1:15000/ui/')
  })

  it('is absent when GATEWAY_UI_URL is unset, empty or not an http URL', () => {
    for (const raw of [undefined, '', 'javascript:alert(1)', 'not a url']) expect(gatewayAnalyticsUrl(raw)).toBeNull()
    table(filled, gatewayAnalyticsUrl(undefined))
    expect(screen.queryByRole('link')).toBeNull()
  })
})

describe('the model cost table', () => {
  it('renders one row per model and shows an unpriced model as unpriced, never $0', () => {
    table(filled, null)
    const rows = within(screen.getByRole('table', { name: 'Cost by model' })).getAllByRole('row').slice(1)
    expect(rows).toHaveLength(2)
    expect(rows[0]?.textContent).toContain('claude-opus-5-5')
    expect(rows[0]?.textContent).toContain('10.0%')
    expect(rows[1]?.textContent).toContain('unpriced')
    expect(rows[1]?.textContent).not.toContain('$0')
    const shareCell = rows[1]?.querySelectorAll('td')[8]
    expect(shareCell?.textContent).toBe('unpriced')
    expect(shareCell?.textContent).not.toContain('0%')
  })

  it('shows an empty state', () => {
    table(empty, null)
    expect(screen.getByText(/No model request was measured in the last 30 days/)).toBeTruthy()
    expect(screen.queryByRole('table')).toBeNull()
  })

  it('shows the four KPI figures, and dashes without data', () => {
    render(createElement(ModelKpis, { models: filled, days: 30 }))
    expect(screen.getByText('Total cost')).toBeTruthy()
    expect(screen.getByText('claude-opus-5-5')).toBeTruthy()
    cleanup()
    render(createElement(ModelKpis, { models: empty, days: 30 }))
    expect(screen.getByText('no accepted ticket yet')).toBeTruthy()
  })

  it('marks the total and the cost per accepted ticket when some spend is unpriced', () => {
    render(createElement(ModelKpis, { models: filled, days: 30 }))
    expect(screen.getAllByText('$4.00 + unpriced')).toHaveLength(1)
    expect(screen.getByText('$2.00 + unpriced')).toBeTruthy()
    expect(screen.getByText('last 30 days, excludes 2 unpriced requests')).toBeTruthy()
    expect(screen.getByText(/2 accepted, all models together, excludes 2 unpriced requests/)).toBeTruthy()
    expect(screen.getByText(/of priced cost/)).toBeTruthy()
    cleanup()
    render(createElement(ModelKpis, { models: { ...filled, hasUnpriced: false, unpricedRequests: 0 }, days: 30 }))
    expect(screen.queryByText(/unpriced/)).toBeNull()
  })
})
