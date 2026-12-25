import { NierButton } from '../app/NierButton'

type Option<T> = { value: T; label: string; disabled?: boolean; title?: string }

export function Segments<T extends string>({ label, options, value, onChange }: {
  label: string; options: readonly Option<T>[]; value: T | ''; onChange: (next: T) => void
}) {
  return <div className="trigger-segments" role="group" aria-label={label}>
    {options.map(option => <NierButton key={option.value} aria-pressed={value === option.value}
      variant={value === option.value ? 'primary' : 'secondary'} disabled={option.disabled} title={option.title}
      onClick={() => { if (option.value !== value) onChange(option.value) }}>{option.label}</NierButton>)}
  </div>
}
