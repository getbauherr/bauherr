'use client'
import { makeAssistantToolUI } from '@assistant-ui/react'
import { CheckIcon, PinIcon } from 'lucide-react'
import Link from '@/components/Link'
import { useContext } from 'react'
import {
  DOWN_TOOL,
  FAILED_TOOL,
  TURN_TOOL,
  type DownArgs,
  type FailedArgs,
  type TurnArgs,
} from '../../../lib/inbox-thread'
import { RefChip } from '../../ticket/RefChip'
import { Button } from '../../ui/button'
import { BriefChatContext } from './brief-chat'

function Compact({ args }: { args: TurnArgs }) {
  const lead = args.owner.chip ? `${args.owner.chip.label}: ` : ''
  return (
    <p className="small text-muted-foreground m-0 flex items-center gap-2">
      <CheckIcon className="text-ok size-3.5 shrink-0" aria-hidden />
      <span className="truncate">
        {lead}
        {args.owner.text}
      </span>
    </p>
  )
}

function Turn({ args }: { args: TurnArgs }) {
  if (args.compact) return <Compact args={args} />
  return (
    <div className="grid gap-3">
      <div className="bg-accent ml-8 grid gap-1.5 rounded-2xl rounded-br-sm px-4 py-2.5">
        {args.owner.chip && (
          <span className="w-fit">
            <RefChip target={args.owner.chip} />
          </span>
        )}
        <p className="m-0">{args.owner.text}</p>
      </div>
      <div className="mr-4 grid gap-1.5">
        <p className="m-0">
          <PinIcon className="text-muted-foreground mr-1.5 inline size-3.5 align-text-top" aria-label="Factory" />
          {args.reply}
        </p>
        <div className="flex flex-wrap gap-1.5">
          {args.refs.map((target) => (
            <RefChip key={target.ref} target={target} />
          ))}
        </div>
      </div>
    </div>
  )
}

function Failed({ args }: { args: FailedArgs }) {
  const chat = useContext(BriefChatContext)
  return (
    <div role="status" className="border-border grid gap-2 rounded-2xl border border-dashed p-3">
      <p className="small m-0">
        The factory could not refine the Brief with your answer &quot;{args.text}&quot;.{' '}
        {args.closed ? 'The ticket is closed.' : 'Your answer is kept and the other questions continue.'}
      </p>
      {!args.closed && (
        <Button
          type="button"
          variant="outline"
          size="sm"
          className="w-fit"
          disabled={chat?.busy}
          onClick={() => chat?.retry([args.id])}
        >
          Retry
        </Button>
      )}
    </div>
  )
}

function Down({ args }: { args: DownArgs }) {
  const chat = useContext(BriefChatContext)
  return (
    <div role="status" className="border-border grid gap-2 rounded-2xl border border-dashed p-3">
      <p className="small m-0">
        The factory cannot talk right now: no model is connected. Your answers are kept. Send the Brief back to have a
        session rewrite it, or connect a model:{' '}
        <Link href="/settings/connections" className="text-primary hover:underline">
          Settings, Connections
        </Link>
        .
      </p>
      <ul className="small text-muted-foreground m-0 grid list-disc gap-0.5 pl-5">
        {args.answers.map((answer) => (
          <li key={answer.id}>
            {answer.text}
            {answer.question && ' (your question, not answered yet)'}
          </li>
        ))}
      </ul>
      {!args.closed && (
        <Button
          type="button"
          variant="outline"
          size="sm"
          className="w-fit"
          disabled={chat?.busy}
          onClick={() => chat?.retry(args.retryIds)}
        >
          Retry
        </Button>
      )}
    </div>
  )
}

export const RefineDownToolUI = makeAssistantToolUI<DownArgs, string>({
  toolName: DOWN_TOOL,
  render: ({ args }) => <Down args={args} />,
})

export const RefineTurnToolUI = makeAssistantToolUI<TurnArgs, string>({
  toolName: TURN_TOOL,
  render: ({ args }) => <Turn args={args} />,
})

export const RefineFailedToolUI = makeAssistantToolUI<FailedArgs, string>({
  toolName: FAILED_TOOL,
  render: ({ args }) => <Failed args={args} />,
})
