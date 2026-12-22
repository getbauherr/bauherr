import { useLoaderData, type LoaderFunctionArgs } from 'react-router'
import { api, NotFound } from '@/api/client'
import { idOf } from '@/api/session'
import { AutoRefresh } from '@/components/AutoRefresh'
import { PageTitle } from '@/components/PageTitle'
import { NowBox } from '@/components/request/NowBox'
import { RequestAbout } from '@/components/request/RequestAbout'
import { RequestComposer } from '@/components/request/RequestComposer'
import { RequestTimeline } from '@/components/request/RequestTimeline'
import { WordBadge } from '@/components/WordBadge'
import type { RequestStory } from '@/core/views/request-story'
import { TICKET_TABLES } from '@/lib/change-tables'
import { chipOf } from '@/lib/request-words'

const DIFFERENT = 'Tell us what is different from what you asked for'

export function loader({ params }: LoaderFunctionArgs) {
  const recordId = idOf(params.id)
  if (!recordId) throw new NotFound()
  return api.get<RequestStory>(`/api/requests/records/${recordId}`)
}

export function Component() {
  const story = useLoaderData<typeof loader>()
  return (
    <>
      <PageTitle>{`Request #${story.number}`}</PageTitle>
      <header className="flex flex-wrap items-center gap-3">
        <span className="small text-muted-foreground">{`#${story.number}`}</span>
        <h1 className="m-0">{story.title}</h1>
        <WordBadge word={chipOf(story)} />
      </header>
      <div className="grid items-start gap-6 lg:grid-cols-[minmax(0,1fr)_320px]">
        <div className="grid min-w-0 gap-4">
          <NowBox story={story} />
          <RequestTimeline story={story} />
          <RequestComposer
            recordId={story.recordId}
            placeholder={story.status === 'result-ready' ? DIFFERENT : undefined}
          />
        </div>
        <RequestAbout story={story} />
      </div>
      <AutoRefresh tables={TICKET_TABLES} />
    </>
  )
}
