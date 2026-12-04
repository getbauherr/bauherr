'use client'
import { useContext, useState } from 'react'
import { OWN_ANSWER } from '../../../../core/decisions'
import type { DecisionModel } from '../../lib/inbox-decision'
import { canConfirm, initialForm, inputOf, receiptOf, type FormState } from '../../lib/inbox-input'
import { CHOICE_DETAIL } from '../../lib/inbox-words'
import { OptionText } from '../assistant-ui/elements/option-list-rows'
import { RefChip } from '../ticket/RefChip'
import { Badge } from '../ui/badge'
import { Button } from '../ui/button'
import { OWN_ID, OwnRow, ROOT, Radio, rowClass } from './brief/AskCard'
import { BriefChatContext } from './brief/brief-chat'
import { CriteriaPicker, NoteField, OpenAnswers } from './DecisionParts'
import { Receipt } from './Receipt'
import type { Pending } from './use-pending-decisions'

type Props = { model: DecisionModel; pending: Pending; onOwn?: (text: string) => void }

const primaryOf = (model: DecisionModel): string =>
  model.options.find((option) => option.tier === 'primary')?.choice ?? model.options[0]?.choice ?? ''

function useDecision({ model, pending, onOwn }: Props) {
  const primary = primaryOf(model)
  const [form, setForm] = useState<FormState>(() => initialForm(model))
  const [picked, setPicked] = useState(primary)
  const [text, setText] = useState('')
  const own = picked === OWN_ID
  const option = model.options.find((candidate) => candidate.choice === picked)
  const ready = own ? text.trim() !== '' : option !== undefined && canConfirm(option, form)
  const send = () => {
    if (!ready) return
    if (own) {
      onOwn?.(text.trim())
      setText('')
      return setPicked(primary)
    }
    if (!option) return
    pending.stage({
      key: model.key,
      recordId: model.recordId,
      number: model.number,
      receipt: receiptOf(option, form.ticked),
      input: inputOf(model, option, form),
    })
  }
  const writeOwn = (value: string) => {
    setText(value)
    setPicked(OWN_ID)
  }
  return { primary, form, setForm, picked, setPicked, text, writeOwn, own, option, ready, send }
}

type State = ReturnType<typeof useDecision>

function Options({ model, state }: { model: DecisionModel; state: State }) {
  const { primary, picked, setPicked } = state
  return (
    <>
      {model.options.map((candidate) => (
        <Button
          key={candidate.choice}
          variant="ghost"
          role="radio"
          aria-checked={picked === candidate.choice}
          onClick={() => setPicked(candidate.choice)}
          className={rowClass(picked === candidate.choice)}
        >
          <Radio on={picked === candidate.choice} />
          <OptionText
            option={{
              id: candidate.choice,
              label: candidate.choice === primary ? `${candidate.label} (Recommended)` : candidate.label,
              description: CHOICE_DETAIL[candidate.choice] ?? '',
            }}
          />
        </Button>
      ))}
    </>
  )
}

function Extras({ model, state }: { model: DecisionModel; state: State }) {
  const { option, form, setForm, picked, primary } = state
  return (
    <>
      {option?.criteria && model.criteria && (
        <CriteriaPicker
          criteria={model.criteria}
          ticked={form.ticked}
          onChange={(ticked) => setForm({ ...form, ticked })}
        />
      )}
      {option?.note && (
        <NoteField
          spec={option.note}
          value={form.note}
          focus={picked !== primary}
          onChange={(note) => setForm({ ...form, note })}
        />
      )}
    </>
  )
}

function RetryMissing({ retryIds }: { retryIds: number[] }) {
  const chat = useContext(BriefChatContext)
  return (
    <Button variant="outline" disabled={chat?.busy} onClick={() => chat?.retry(retryIds)}>
      Retry
    </Button>
  )
}

export function DecisionCard(props: Props) {
  const { model, pending, onOwn } = props
  const state = useDecision(props)
  const staged = pending.staged[model.key]
  if (staged) {
    const { recordId, number, key } = model
    return <Receipt staged={staged} recordId={recordId} number={number} onUndo={() => pending.undo(key)} />
  }
  const hasOwnOption = model.options.some((candidate) => candidate.choice === OWN_ANSWER)
  const { form, setForm } = state
  return (
    <div className={ROOT} data-open-decision>
      {model.ref && (
        <div className="flex px-2">
          <RefChip target={model.ref} />
        </div>
      )}
      <div className="grid gap-1 px-2">
        <h3 className="m-0 text-lg leading-tight font-bold">{model.headline}</h3>
        <p className="small text-muted-foreground m-0">{model.reason}</p>
      </div>
      {model.items.length > 0 && (
        <ul className="small m-0 grid list-disc gap-1 pl-7">
          {model.items.map((item) => (
            <li key={item}>{item}</li>
          ))}
        </ul>
      )}
      <OpenAnswers
        answers={model.answers}
        chosen={form.answers}
        onChange={(id, to) => setForm({ ...form, answers: { ...form.answers, [id]: to } })}
      />
      <div role="radiogroup" aria-label={model.headline} className="grid gap-0.5">
        <Options model={model} state={state} />
        {onOwn && !hasOwnOption && (
          <OwnRow
            on={state.own}
            text={state.text}
            onPick={() => state.setPicked(OWN_ID)}
            onText={state.writeOwn}
            onEnter={state.send}
          />
        )}
      </div>
      <Extras model={model} state={state} />
      <div className="flex items-center gap-2">
        <Button disabled={!state.ready} onClick={state.send}>
          Answer
        </Button>
        {model.missing && <RetryMissing retryIds={model.missing.retryIds} />}
        {state.picked === state.primary && <Badge variant="accent">Recommended</Badge>}
      </div>
    </div>
  )
}
