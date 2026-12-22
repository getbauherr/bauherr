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
