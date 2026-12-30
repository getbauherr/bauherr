import { useLoaderData, type LoaderFunctionArgs } from 'react-router'
import { api } from '@/api/client'
import { meOf, queryOf } from '@/api/session'
import type { MemoryVersion, MemoryView } from '@/api/types/pages'
import { EmptyState } from '@/components/EmptyState'
import Link from '@/components/Link'
import { MemoryEditor } from '@/components/memory/MemoryEditor'
import { MemorySide } from '@/components/memory/MemorySide'
import type { VersionRow } from '@/components/memory/MemoryVersions'
import { ScopeSelect } from '@/components/memory/ScopeSelect'
import { PageTitle } from '@/components/PageTitle'
import { Button } from '@/components/ui/button'
import { shortDate } from '@/lib/format'
import { lineCount } from '@/lib/memory-checks'
import { scopeOptions } from '@/lib/memory-scope'
import { useMe } from '@/lib/shell-context'

const FACTORY_ONLY = 'Only an Admin changes the factory document.'
const BAUHERR_ONLY = 'Only a Bauherr of this Workspace changes this document.'

export async function loader(args: LoaderFunctionArgs) {
  if (!meOf(args).current) return null
  return api.get<MemoryView>('/api/memory', queryOf(args.request, 'scope', 'product'))
}

const who = (version: MemoryVersion, me: string): string =>
  version.reason === 'retro' ? 'Retro' : version.author === me ? 'you' : (version.authorEmail ?? 'someone')

const rowsOf = (versions: MemoryVersion[], me: string): VersionRow[] =>
  versions.map((version, index) => ({
    id: version.id,
    number: versions.length - index,
    body: version.body,
    label: who(version, me),
    date: shortDate(version.at),
  }))

const lastChange = (version: MemoryVersion | undefined, me: string): string | null =>
  version
    ? `${who(version, me).replace(/^you$/, 'You')}, ${shortDate(version.at)}, ${
        version.reason === 'retro' ? 'agreed in a Retro' : 'edited directly'
      }`
    : null

function Document({ view, me }: { view: MemoryView; me: string }) {
  const { choice, body, versions, maxLines, mayChange, repoFiles } = view
  return (
    <div className="grid items-start gap-6 lg:grid-cols-[minmax(0,1fr)_300px]">
      <MemoryEditor
        key={`${view.current}-${versions[0]?.id ?? 0}`}
        choice={choice}
        initial={body}
        maxLines={maxLines}
        mayChange={mayChange}
        whoMay={choice.scope === 'factory' ? FACTORY_ONLY : BAUHERR_ONLY}
      />
      <MemorySide
        versions={rowsOf(versions, me)}
        last={lastChange(versions[0], me)}
        lines={lineCount(body)}
        maxLines={maxLines}
        repoFiles={repoFiles}
      />
    </div>
  )
}

export function Component() {
  const view = useLoaderData<typeof loader>()
  const me = useMe()
  if (!view || !me.current) return <EmptyState text="You have no Workspace yet." />
  return (
    <>
      <PageTitle>Memory</PageTitle>
      <div className="flex flex-wrap items-center gap-3">
        <h1 className="title">Memory</h1>
        <ScopeSelect value={view.current} options={scopeOptions(me.current.name, view.products)} />
        <Button variant="outline" className="ml-auto" asChild>
          <Link href="/memory/retro">Retro</Link>
        </Button>
      </div>
      <Document view={view} me={String(me.id)} />
    </>
  )
}
