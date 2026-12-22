import { createElement, type ReactElement } from 'react'
import { createMemoryRouter, RouterProvider } from 'react-router'

export const routerOf = (element: ReactElement, path = '/') =>
  createMemoryRouter([{ path: '*', element }], { initialEntries: [path] })

export const inRouter = (element: ReactElement, path = '/'): ReactElement =>
  createElement(RouterProvider, { router: routerOf(element, path) })
