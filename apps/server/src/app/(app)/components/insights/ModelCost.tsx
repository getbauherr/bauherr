import type { ModelCostRow, ModelCostView } from '../../../../core/views/model-cost-view'
import { usd } from '../../lib/format'
import { percent } from '../../lib/insights'
import { Table } from '../ui/table'

const NUM = 'mono text-right'
const SPARK_WIDTH = 96
const SPARK_HEIGHT = 28

function Kpi({ value, label, note }: { value: string; label: string; note: string }) {
  return (
    <div className="grid gap-0.5 rounded-md border border-border bg-card px-4 py-3.5">
      <dd className="order-1 m-0 text-2xl font-semibold leading-[30px] tabular-nums [overflow-wrap:anywhere]">
        {value}
      </dd>
      <dt className="order-2 text-muted-foreground">{label}</dt>
      <dd className="small order-3 m-0 text-muted-foreground">{note}</dd>
    </div>
  )
}

export function ModelKpis({ models, days }: { models: ModelCostView; days: number }) {
  const { top } = models
  const unpricedNote = `excludes ${models.unpricedRequests} unpriced requests`
  const priced = (cost: number | null): string =>
    !models.hasUnpriced || cost === null ? usd(cost) : cost === 0 ? 'unpriced' : `${usd(cost)} + unpriced`
  return (
    <dl aria-label="Model cost" className="m-0 grid grid-cols-2 gap-3 md:grid-cols-4">
      <Kpi
        value={models.rows.length === 0 ? '—' : priced(models.total)}
        label="Total cost"
        note={models.hasUnpriced ? `last ${days} days, ${unpricedNote}` : `last ${days} days`}
      />
      <Kpi
        value={priced(models.perAccepted)}
        label="Cost per accepted ticket"
        note={
          models.accepted === 0
            ? 'no accepted ticket yet'
            : `${models.accepted} accepted, all models together${models.hasUnpriced ? `, ${unpricedNote}` : ''}`
        }
      />
      <Kpi
        value={models.failedShare === null ? '—' : `${(models.failedShare * 100).toFixed(1)}%`}
        label="Failed requests"
        note={models.requests === 0 ? 'no request measured' : `of ${models.requests} gateway requests`}
      />
      <Kpi
        value={top ? top.model : '—'}
        label="Most expensive model"
        note={
          top ? `${usd(top.cost)} (${percent(top.share)} of priced cost)` : 'none yet'
        }
      />
    </dl>
  )
}

export function Sparkline({ values, label }: { values: number[]; label: string }) {
  const max = Math.max(...values, 0)
  const step = values.length > 1 ? SPARK_WIDTH / (values.length - 1) : 0
  const height = (value: number): number => SPARK_HEIGHT - 2 - (max === 0 ? 0 : (value / max) * (SPARK_HEIGHT - 4))
  const points = values.map((value, i) => `${(i * step).toFixed(1)},${height(value).toFixed(1)}`).join(' ')
  return (
    <svg
      role="img"
      aria-label={label}
      width={SPARK_WIDTH}
      height={SPARK_HEIGHT}
      viewBox={`0 0 ${SPARK_WIDTH} ${SPARK_HEIGHT}`}
    >
      <polyline fill="none" stroke="currentColor" strokeWidth="1.5" className="text-primary" points={points} />
    </svg>
  )
}

function ShareBar({ share }: { share: number | null }) {
  if (share === null) return <span className="text-muted-foreground">unpriced</span>
  return (
    <span className="inline-flex items-center gap-2">
      <span className="inline-block h-2 w-24 overflow-hidden rounded-full bg-muted" aria-hidden="true">
        <span className="block h-full bg-primary" style={{ width: `${Math.round(share * 100)}%` }} />
      </span>
      <span className="mono">{percent(share)}</span>
    </span>
  )
}

function CostCell({ row }: { row: ModelCostRow }) {
  if (row.cost === null) return <span className="text-muted-foreground">unpriced</span>
  return (
    <>
      {usd(row.cost)}
      {row.unpriced && <span className="small block text-muted-foreground">some requests unpriced</span>}
    </>
  )
}

function ModelRow({ row }: { row: ModelCostRow }) {
  const failedClass = (row.failedShare ?? 0) >= 0.05 ? 'font-semibold text-destructive' : ''
  return (
    <tr>
      <td>{row.model}</td>
      <td>
        {row.provider}
        {row.connection && <span className="small block text-muted-foreground">{row.connection}</span>}
      </td>
      <td className={NUM}>{row.runs}</td>
      <td className={NUM}>{row.requests}</td>
      <td className={`${NUM} ${failedClass}`}>
        {row.failedShare === null ? '—' : `${(row.failedShare * 100).toFixed(1)}%`}
      </td>
      <td className={NUM}><CostCell row={row} /></td>
      <td className={NUM}>{usd(row.perAccepted)}</td>
      <td className="pl-6"><Sparkline values={row.series} label={`Daily cost of ${row.model}`} /></td>
      <td className="pl-6"><ShareBar share={row.share} /></td>
    </tr>
  )
}

function ModelRows({ models }: { models: ModelCostView }) {
  return (
    <>
      <Table aria-label="Cost by model" className="[&_td]:whitespace-nowrap [&_th]:whitespace-nowrap">
        <thead>
          <tr>
            <th scope="col">Model</th>
            <th scope="col">Provider</th>
            <th scope="col" className="text-right!">Runs</th>
            <th scope="col" className="text-right!">Requests</th>
            <th scope="col" className="text-right!">Failed</th>
            <th scope="col" className="text-right!">Cost</th>
            <th scope="col" className="text-right!">Per accepted ticket</th>
            <th scope="col" className="pl-6!">Daily cost</th>
            <th scope="col" className="pl-6!">Share of cost</th>
          </tr>
        </thead>
        <tbody>{models.rows.map((row) => <ModelRow key={row.key} row={row} />)}</tbody>
      </Table>
      <p className="small text-muted-foreground">
        Failed requests are counted and priced, not dropped. An unpriced request is never shown as $0.
        Shares are of priced cost only.
      </p>
    </>
  )
}

type TableProps = { models: ModelCostView; days: number; analyticsUrl: string | null }

export function ModelCostTable({ models, days, analyticsUrl }: TableProps) {
  return (
    <section aria-labelledby="models" className="grid gap-3 rounded-md border border-border bg-card p-4">
      <div className="flex items-center gap-3">
        <h2 id="models" className="label text-muted-foreground">Models and providers</h2>
        {analyticsUrl && (
          <a
            href={analyticsUrl}
            target="_blank"
            rel="noreferrer"
            className="ml-auto text-primary underline hover:no-underline"
          >
            Open in gateway analytics (cost by model)
          </a>
        )}
      </div>
      {models.rows.length === 0 ? (
        <div className="grid gap-1 py-8 text-center text-muted-foreground">
          <p>No model request was measured in the last {days} days.</p>
          <p>Cost per model appears here after the next finished run is measured.</p>
        </div>
      ) : (
        <ModelRows models={models} />
      )}
    </section>
  )
}
