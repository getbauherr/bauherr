import { cleanup, render, screen } from '@testing-library/react'
import { createElement } from 'react'
import { afterEach, describe, expect, it } from 'bun:test'
import { Breadcrumbs } from '@/components/Breadcrumbs'
import { inRouter } from './helpers/router'

afterEach(cleanup)

describe('Breadcrumbs', () => {
  it('names the Releases page after its nav entry', () => {
    render(inRouter(createElement(Breadcrumbs), '/releases'))
    expect(screen.getByRole('navigation', { name: 'Breadcrumb' }).textContent).toBe('Releases')
  })
})
