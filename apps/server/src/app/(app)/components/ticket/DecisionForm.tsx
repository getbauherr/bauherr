'use client'
import { useCallback, useRef, useState, useTransition, type ReactNode } from 'react'
import { NOTE_MAX } from '../../../../core/limits'
import { decideTicket } from '../../(shell)/tickets/actions'
import { Button } from '../ui/button'
import { conversationApi } from '../conversation/conversation-api'
import { CommentRuntime } from './CommentRuntime'
import { CommentToggle, DecisionComment } from './DecisionComment'
import { useComment } from './useComment'

export type DecisionAction = {
  choice: string
  label: string
  variant: 'default' | 'outline' | 'danger'
  prompt?: string
  say?: string
}

type Props = {
  recordId: number
  ask: string
  seq: number
  sentence?: string | undefined
  actions: DecisionAction[]
  children: ReactNode
}

const api = conversationApi()

const attachFiles = async (ensure: () => Promise<number>, note: string, fileIds: number[]): Promise<string | null> => {
  if (fileIds.length === 0) return null
  try {
    await api.send(await ensure(), note, fileIds)
    return null
  } catch (failure) {
    return failure instanceof Error ? failure.message : 'The attached files were not saved.'
  }
}

function ActionBar(props: {
  sentence: string | undefined
  actions: DecisionAction[]
  error: string | null
  pending: boolean
  onPress: (action: DecisionAction) => void
}) {
  return (
    <div
      data-testid="action-bar"
      className="flex flex-wrap items-center gap-2 rounded-b-md border-t border-border bg-card px-4 py-3"
    >
      {props.sentence ? (
        <p className="min-w-full flex-[1_1_20ch] sm:mr-auto sm:min-w-0">{props.sentence}</p>
      ) : (
        <span className="sm:mr-auto" />
      )}
      {props.error && <span role="alert" className="small text-destructive">{props.error}</span>}
      {props.actions.map((action) => (
        <Button
          key={action.choice}
          type="button"
          variant={action.variant === 'danger' ? 'outline' : action.variant}
          className={action.variant === 'danger' ? 'text-destructive' : undefined}
          disabled={props.pending}
          onClick={() => props.onPress(action)}
        >
          {action.label}
        </Button>
      ))}
    </div>
  )
}

type Attach = { ensure: () => Promise<number>; forget: () => void }

function Form({ recordId, ask, seq, sentence, actions, children, ensure, forget }: Props & Attach) {
  const comment = useComment()
  const [error, setError] = useState<string | null>(null)
  const [pending, start] = useTransition()

  const send = (action: DecisionAction) =>
    start(async () => {
      const note = comment.empty ? {} : { note: comment.note }
      const result = await decideTicket({ recordId, ask, seq, choice: action.choice, ...note })
      const attached = comment.fileIds
      if (result.error) return setError(result.error)
      const failure = await attachFiles(ensure, comment.note, attached)
      setError(failure)
      forget()
      comment.reset()
    })

  const press = (action: DecisionAction) => {
    setError(null)
    if (!action.prompt || !comment.empty) return send(action)
    comment.demand(`${action.say ?? 'Write a comment'}, then press ${action.label} again.`, action.prompt)
  }

  return (
    <form onSubmit={(event) => event.preventDefault()} className="contents">
      {children}
      {comment.open ? (
        <DecisionComment
          left={NOTE_MAX - comment.note.length}
          max={NOTE_MAX}
          hint={comment.hint}
          missing={comment.empty ? comment.missing : null}
          areaRef={comment.area}
        />
      ) : (
        <CommentToggle onOpen={() => comment.reveal(null)} />
      )}
      <ActionBar sentence={sentence} actions={actions} error={error} pending={pending} onPress={press} />
    </form>
  )
}

function Keyed(props: Props) {
  const conversation = useRef<Promise<number> | null>(null)
  const title = `Ticket ${props.recordId} comment`
  const { recordId } = props
  const ensure = useCallback(() => (conversation.current ??= api.create(undefined, title, recordId)), [title, recordId])
  const forget = useCallback(() => {
    conversation.current = null
  }, [])
  return (
    <CommentRuntime conversation={ensure}>
      <Form {...props} ensure={ensure} forget={forget} />
    </CommentRuntime>
  )
}

export function DecisionForm(props: Props) {
  return <Keyed key={`${props.ask}:${props.seq}`} {...props} />
}
