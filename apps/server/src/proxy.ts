import { NextResponse, type NextRequest } from 'next/server'

const LEGACY_TABS: Record<string, string | null> = { brief: 'brief', result: 'verify', activity: null }

export const legacyTicketUrl = (url: URL): URL | null => {
  const tab = url.searchParams.get('tab')
  if (tab === null || !(tab in LEGACY_TABS)) return null
  const moved = new URL(url)
  moved.searchParams.delete('tab')
  const stage = LEGACY_TABS[tab]
  if (stage) moved.searchParams.set('stage', stage)
  return moved
}

export const proxy = (req: NextRequest) => {
  if (req.nextUrl.pathname.startsWith('/tickets/')) {
    const moved = legacyTicketUrl(req.nextUrl)
    return moved ? NextResponse.redirect(moved, 307) : NextResponse.next()
  }
  return process.env.BAUHERR_ENABLE_ADMIN === '1'
    ? NextResponse.next()
    : NextResponse.redirect(new URL('/settings', req.url), 307)
}

export const config = { matcher: ['/admin', '/admin/:path*', '/tickets/:id'] }
