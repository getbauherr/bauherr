'use client'
import { useNavigate } from 'react-router'
import { NativeSelect } from '../ui/native-select'

export function ScopeSelect({ value, options }: { value: string; options: { value: string; label: string }[] }) {
  const navigate = useNavigate()
  return (
    <NativeSelect
      aria-label="Document"
      value={value}
      onChange={(event) => void navigate(`/memory?scope=${event.target.value}`)}
      className="min-w-[220px]"
    >
      {options.map((option) => (
        <option key={option.value} value={option.value}>
          {option.label}
        </option>
      ))}
    </NativeSelect>
  )
}
