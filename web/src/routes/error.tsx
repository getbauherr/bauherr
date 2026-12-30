import { isRouteErrorResponse, useRouteError } from 'react-router'
import { ApiError, NotFound } from '@/api/client'
import { EmptyState } from '@/components/EmptyState'

export function NotFoundPage() {
  return <EmptyState text="This page does not exist." action={{ href: '/', label: 'Back' }} />
}

export function RouteError() {
  const error = useRouteError()
  if (error instanceof NotFound || (isRouteErrorResponse(error) && error.status === 404)) return <NotFoundPage />
  return <EmptyState text={error instanceof ApiError ? error.message : 'Something went wrong. Reload the page.'} />
}
