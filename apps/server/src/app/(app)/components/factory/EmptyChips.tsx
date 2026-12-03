type Chip = { stage: string; name: string; count: string }

export function EmptyChips({ chips }: { chips: Chip[] }) {
  if (chips.length === 0) return null
  return (
    <ul aria-label="Empty stages" className="m-0 mb-3 flex list-none flex-wrap gap-1.5 p-0">
      {chips.map(({ stage, name, count }) => (
        <li
          key={stage}
          className="small flex items-baseline gap-1.5 rounded-full bg-muted/60 px-2.5 py-0.5 text-muted-foreground"
        >
          <span>{name}</span>
          <span className="mono">{count}</span>
        </li>
      ))}
    </ul>
  )
}
