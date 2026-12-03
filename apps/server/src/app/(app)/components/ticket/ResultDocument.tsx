'use client'
import { ChevronRightIcon } from 'lucide-react'
import { useContext, useEffect, useState } from 'react'
import { cn } from '@/lib/utils'
import { BriefChatContext } from '../inbox/brief/brief-chat'
import { Part } from '../inbox/brief/BriefDocument'
import { CRITERION_WORDS, PROOF_WORDS, VERIFY_WORDS } from '../../lib/ticket'
import { isMet, type ResultCriterion, type ResultModel } from '../../lib/ticket-result'
import type { StatusWord } from '../../lib/status-words'
import { Button } from '../ui/button'
import { WordBadge } from '../WordBadge'
import { BeforeAfter } from './BeforeAfter'
import { ForgeLink } from './ForgeLink'
import { ImageGallery } from './ImageGallery'
import { Terminal } from './Terminal'

const NOT_MET: StatusWord = { word: 'Not met', tone: 'destructive', mark: 'cross' }

const wordOf = ({ status }: ResultCriterion): StatusWord => (isMet(status) ? CRITERION_WORDS[status] : NOT_MET)

function Proof({ proof }: { proof: ResultCriterion['proofs'][number] }) {
  return (
    <li className="grid gap-1">
      <span className="small text-muted-foreground">{PROOF_WORDS[proof.kind] ?? proof.kind}</span>
      {proof.body !== null && <Terminal text={proof.body} />}
      {proof.attachment !== null && <ImageGallery images={[proof.attachment]} captions />}
      {proof.url !== null && <ForgeLink href={proof.url} label={proof.url} />}
    </li>
  )
}

type RowProps = { item: ResultCriterion; open: boolean; onToggle: () => void }

function Criterion({ item, open, onToggle }: RowProps) {
  return (
    <li id={`ref-${item.id}`} className="scroll-mt-40 border-b border-border last:border-b-0">
      <Button
        variant="ghost"
        aria-expanded={open}
        onClick={onToggle}
        className="h-auto w-full justify-start gap-3 px-1 py-2.5 text-start font-normal whitespace-normal"
      >
        <ChevronRightIcon className={cn('size-4 shrink-0 transition-transform', open && 'rotate-90')} aria-hidden />
        <span className="mono text-muted-foreground">{item.id.toUpperCase()}</span>
        <span className="small min-w-0 flex-1">{item.text}</span>
        <WordBadge word={wordOf(item)} />
        <span className="small text-muted-foreground hidden sm:inline">{VERIFY_WORDS[item.verify.kind]}</span>
      </Button>
      {open && (
        <div className="grid gap-2 pb-3 pl-8">
          <p className="small text-muted-foreground m-0">{item.verify.how}</p>
          {item.proofs.length === 0 ? (
            <p className="small m-0">No proof recorded.</p>
          ) : (
            <ul className="m-0 grid list-none gap-3 p-0">
              {item.proofs.map((proof) => (
                <Proof key={proof.id} proof={proof} />
              ))}
            </ul>
          )}
        </div>
      )}
    </li>
  )
}

function Criteria({ model }: { model: ResultModel }) {
  const [open, setOpen] = useState(model.open)
  const flash = useContext(BriefChatContext)?.flash
  useEffect(() => {
    if (!flash || !model.criteria.some((item) => item.id === flash)) return
    setOpen((now) => (now.includes(flash) ? now : [...now, flash]))
  }, [flash, model.criteria])
  const toggle = (id: string) =>
    setOpen((now) => (now.includes(id) ? now.filter((other) => other !== id) : [...now, id]))
  return (
    <ol className="m-0 grid list-none gap-0 p-0">
      {model.criteria.map((item) => (
        <Criterion
          key={item.id}
          item={item}
          open={open.includes(item.id)}
          onToggle={() => toggle(item.id)}
        />
      ))}
    </ol>
  )
}

const List = ({ items, tags }: { items: string[]; tags?: string[] }) => (
  <ul className="small m-0 grid list-disc gap-1.5 pl-5">
    {items.map((item, index) => (
      <li key={item}>
        {item}
        {tags && <span className="text-muted-foreground"> {tags[index]}</span>}
      </li>
    ))}
  </ul>
)

export function ResultDocument({ model }: { model: ResultModel }) {
  const asked = model.asked === null ? null : 'criteria'
  const p = { flash: null, asked } as const
  return (
    <article className="grid min-w-0 gap-2">
      <Part id="goal" title="Summary" {...p}>
        <p className="m-0">{model.summary}</p>
      </Part>
      <Part id="criteria" title="Criteria and proof" {...p}>
        <Criteria model={model} />
      </Part>
      {model.pairs.length > 0 && (
        <Part id="mockups" title="Before and after" {...p}>
          <BeforeAfter pairs={model.pairs} />
        </Part>
      )}
      {model.changes.length > 0 && (
        <Part id="plan" title="What changed" {...p}>
          <List items={model.changes.map((change) => change.text)} tags={model.changes.map((c) => c.tag)} />
        </Part>
      )}
      {model.walkthrough.length > 0 && (
        <Part id="flow" title="Walkthrough" {...p}>
          <List items={model.walkthrough} />
        </Part>
      )}
      <Part id="out" title="Not verified" {...p}>
        {model.notVerified.length > 0 ? (
          <List items={model.notVerified} />
        ) : (
          <p className="small m-0">Nothing listed.</p>
        )}
        {model.factory.length > 0 && (
          <>
            <h3 className="small mt-3 mb-1 font-medium">Decided without you</h3>
            <List items={model.factory} />
          </>
        )}
      </Part>
    </article>
  )
}
