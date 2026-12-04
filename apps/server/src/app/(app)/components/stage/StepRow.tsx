import {
  BrainIcon,
  CircleCheckIcon,
  CircleHelpIcon,
  FileTextIcon,
  PencilIcon,
  SendIcon,
  StickyNoteIcon,
  TerminalIcon,
  TriangleAlertIcon,
  type LucideIcon,
} from 'lucide-react'
import { cn } from '@/lib/utils'
import type { StepKind } from '../../../../core/run/steps'
import type { FeedStep } from '../../../../core/views/run-feed'
import { clock } from '../../lib/ticket'
import { Terminal } from '../ticket/Terminal'

const ICONS: Record<StepKind, { icon: LucideIcon; tone: string }> = {
  thinking: { icon: BrainIcon, tone: 'bg-secondary text-muted-foreground' },
  read: { icon: FileTextIcon, tone: 'bg-accent text-primary' },
  edit: { icon: PencilIcon, tone: 'bg-accent text-primary' },
  command: { icon: TerminalIcon, tone: 'bg-accent text-primary' },
  test: { icon: CircleCheckIcon, tone: 'bg-success-soft text-success' },
  error: { icon: TriangleAlertIcon, tone: 'bg-danger-soft text-danger' },
  question: { icon: CircleHelpIcon, tone: 'bg-warn-soft text-warn' },
  steer: { icon: SendIcon, tone: 'bg-accent text-primary' },
  note: { icon: StickyNoteIcon, tone: 'bg-secondary text-muted-foreground' },
}

const CODE = 'mono rounded-sm bg-secondary px-1'

const LEAD: Partial<Record<StepKind, string>> = { question: 'Asked you: ', steer: 'You steered: ' }

function Files({ files }: { files: string[] }) {
  return (
    <>
      {files.map((file, index) => (
        <span key={file}>
          {index > 0 && ', '}
          <span className={CODE}>{file}</span>
        </span>
      ))}
    </>
  )
}

function Body({ step }: { step: FeedStep }) {
  const lead = LEAD[step.kind]
  const filed = step.kind === 'read' || step.kind === 'edit'
  return (
    <p className={cn('m-0 [overflow-wrap:anywhere]', step.kind === 'thinking' && 'text-muted-foreground')}>
      {lead && <strong>{lead}</strong>}
      {step.kind === 'command' ? (
        <>
          Ran <span className={CODE}>{step.text}</span>
        </>
      ) : (
        step.text
      )}
      {filed && step.files.length > 0 && (
        <>
          {' '}
          <Files files={step.files} />
        </>
      )}
    </p>
  )
}

function Meta({ step }: { step: FeedStep }) {
  const when = step.status === 'running' ? 'now' : clock(step.at)
  if (step.steer) {
    const read = step.steer.readAt ? `read by the builder ${clock(step.steer.readAt)}` : 'sent, not read yet'
    return (
      <span className="small text-muted-foreground">
        {when} · {read}
      </span>
    )
  }
  const count = step.kind === 'read' && step.files.length > 0 ? ` · ${step.files.length} files` : ''
  return (
    <span className="small text-muted-foreground">
      {when}
      {count}
    </span>
  )
}

export function StepRow({ step }: { step: FeedStep }) {
  const { icon: Icon, tone } = ICONS[step.kind]
  const running = step.status === 'running'
  const failed = step.status === 'failed' || step.kind === 'error'
  return (
    <li
      data-kind={step.kind}
      data-status={step.status}
      className={cn(
        'grid grid-cols-[28px_minmax(0,1fr)] gap-3 border-b border-border py-2.5 last:border-b-0',
        running && 'rounded-md bg-accent/50 px-2',
      )}
    >
      <span
        className={cn(
          'flex size-7 items-center justify-center rounded-lg',
          running ? 'bg-primary text-primary-foreground motion-safe:animate-pulse' : tone,
        )}
      >
        <Icon className="size-3.5" aria-hidden />
      </span>
      <div className="grid min-w-0 gap-0.5">
        <Body step={step} />
        <Meta step={step} />
        {step.output && (
          <details className="mt-1" open={failed}>
            <summary className="small cursor-pointer text-muted-foreground">
              {step.kind === 'thinking' ? 'Show reasoning' : 'Show output'}
            </summary>
            <div className="mt-1.5">
              <Terminal text={step.output} />
            </div>
          </details>
        )}
      </div>
    </li>
  )
}
