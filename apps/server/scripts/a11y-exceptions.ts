export const exceptions: Record<string, string> = {
  '/admin/[[...segments]]': 'Payload admin UI, not our markup; hidden from users (no /admin link)',
  '/runs/[id]': 'Redirects to the ticket on the stage of the run; the ticket page has its own scans',
}
