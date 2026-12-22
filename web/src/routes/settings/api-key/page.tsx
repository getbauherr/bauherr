import { useLoaderData } from 'react-router'
import { mintOwnAgentKey, revokeOwnKey, rotateOwnKey } from '@/api/actions/settings'
import { api } from '@/api/client'
import type { ApiKeyView } from '@/api/types/pages'
import { AutoRefresh } from '@/components/AutoRefresh'
import { AgentKeyForm } from '@/components/connect/AgentKeyForm'
import { AgentKeyTable } from '@/components/connect/AgentKeyTable'
import { SessionsTable } from '@/components/connect/SessionsTable'
import { SettingsForm } from '@/components/SettingsForm'
import { SESSION_TABLES } from '@/lib/change-tables'
import { usePublicUrl } from '@/lib/shell-context'

export function loader() {
  return api.get<ApiKeyView>('/api/settings/api-key')
}

export function Component() {
  const { hasPersonalKey: has, keys, sessions } = useLoaderData<typeof loader>()
  const url = usePublicUrl()
  return (
    <>
      <h2 className="heading">API keys</h2>
      <p className="small text-muted-foreground">
        Connect a Claude Code session to the factory. It acts as you, inside your Workspaces only, but cannot approve
        gates: approve, accept, request changes, review cap. Those stay with you in the UI.
      </p>
      <AgentKeyForm action={mintOwnAgentKey} url={url} />
      {keys.length > 0 && <AgentKeyTable keys={keys} />}
      <SessionsTable sessions={sessions} />
      <AutoRefresh tables={SESSION_TABLES} />
      <h2 className="heading">Personal key (human)</h2>
      <p className="small text-destructive">Never give this key to an agent; it can approve gates.</p>
      {has ? (
        <>
          <p className="small">A personal key is active. It is shown once; rotating replaces it.</p>
          <SettingsForm action={rotateOwnKey} submit="Rotate personal key" confirm="Confirm rotate" />
          <SettingsForm action={revokeOwnKey} submit="Revoke personal key" confirm="Confirm revoke personal" />
        </>
      ) : (
        <SettingsForm action={rotateOwnKey} submit="Create personal key" />
      )}
    </>
  )
}
