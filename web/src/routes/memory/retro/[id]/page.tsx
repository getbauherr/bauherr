import { useLoaderData, type LoaderFunctionArgs } from 'react-router'
import { toOutcomeAction } from '@/api/actions/retro'
import { api, NotFound } from '@/api/client'
import { idOf } from '@/api/session'
import type { RetroView } from '@/api/types/pages'
import { TodoList } from '@/components/assistant-ui/elements/todo-list'
import Link from '@/components/Link'
import { PageTitle } from '@/components/PageTitle'
import { Preparing } from '@/components/retro/Preparing'
import { RetroThread } from '@/components/retro/RetroThread'
import { Button } from '@/components/ui/button'
import { LEVEL_LABEL } from '@/lib/retro'

export function loader({ params }: LoaderFunctionArgs) {
  const id = idOf(params.id)
  if (!id) throw new NotFound()
  return api.get<RetroView>(`/api/retros/${id}`)
}

export function Component() {
  const retro = useLoaderData<typeof loader>()
  const items = retro.agreedProposals
  return (
    <>
      <PageTitle>Retro</PageTitle>
      <h1 className="title">Retro: {retro.label}</h1>
      <div className="grid items-start gap-6 lg:grid-cols-[minmax(0,1fr)_320px]">
        <RetroThread
          retro={retro.id}
          entries={retro.entries}
          agreed={retro.agreed}
          titles={retro.titles}
          open={retro.state !== 'applied'}
          empty={<Preparing retro={retro.id} opening={retro.opening} />}
        />
        <aside className="grid gap-4">
          <section aria-label="Agreed so far">
            <TodoList
              title="Agreed so far"
              description={items.length === 0 ? 'Nothing agreed yet. Accept a proposal or talk it through.' : undefined}
              items={items.map((item) => ({
                id: item.id,
                text: item.title,
                description: LEVEL_LABEL[item.level],
                status: 'done' as const,
              }))}
            />
          </section>
          <form action={toOutcomeAction.bind(null, retro.id)}>
            <Button type="submit">{retro.state === 'applied' ? 'See the outcome' : 'To the outcome'}</Button>
          </form>
          <Link href="/memory" className="small text-primary hover:underline">
            Back to Memory
          </Link>
        </aside>
      </div>
    </>
  )
}
