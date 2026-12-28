// The fields of every form: the label above, what is wrong and the hint below, 36 px high.
import { useId, useState, type ComponentProps, type ReactNode, type Ref } from 'react'
import { EyeIcon, EyeOffIcon } from 'lucide-react'
import { Field, FieldDescription, FieldError, FieldLabel, FieldLegend, FieldSet } from '@/components/ui/field'
import { InputGroup, InputGroupAddon, InputGroupButton, InputGroupInput } from '@/components/ui/input-group'
import { RadioGroup, RadioGroupItem } from '@/components/ui/radio-group'
import type { AccessRight } from '@/lib/engine/types'
import { RIGHTS } from '@/lib/engine/words'

export const PASSWORD_HINT = 'At least 8 characters, with 3 of these: small letter, capital letter, digit, sign'
export const USER_ID_HINT = '2 to 30 small letters, digits, dot, hyphen or underscore'

type Props = Omit<ComponentProps<'input'>, 'onChange' | 'value'> & {
  label: string
  value: string
  onChange: (value: string) => void
  hint?: string
  error?: string
  end?: ReactNode
  ref?: Ref<HTMLInputElement>
}

export function TextField({ label, value, onChange, hint, error, end, ...input }: Props) {
  const id = useId()
  const described = [error && `${id}-error`, hint && `${id}-hint`].filter(Boolean).join(' ')
  return (
    <Field className="gap-[5px]" data-invalid={error ? true : undefined}>
      <FieldLabel htmlFor={id} className="text-foreground">
        {label}
      </FieldLabel>
      <InputGroup className="h-9 bg-card dark:bg-card">
        <InputGroupInput
          id={id}
          value={value}
          onChange={(e) => onChange(e.target.value)}
          aria-invalid={error ? true : undefined}
          aria-describedby={described || undefined}
          autoComplete="off"
          spellCheck={false}
          className="h-full px-2.5 text-xs text-foreground md:text-xs"
          {...input}
        />
        {end && <InputGroupAddon align="inline-end">{end}</InputGroupAddon>}
      </InputGroup>
      {error && (
        <FieldError id={`${id}-error`} className="text-2xs">
          {error}
        </FieldError>
      )}
      {hint && (
        <FieldDescription id={`${id}-hint`} className="mt-0! text-2xs">
          {hint}
        </FieldDescription>
      )}
    </Field>
  )
}

export function PasswordField(props: Omit<Props, 'end' | 'type'>) {
  const [shown, setShown] = useState(false)
  return (
    <TextField
      {...props}
      type={shown ? 'text' : 'password'}
      end={
        <InputGroupButton size="icon-xs" aria-label={shown ? 'Hide password' : 'Show password'} aria-pressed={shown} onClick={() => setShown(!shown)}>
          {shown ? <EyeOffIcon className="size-4" /> : <EyeIcon className="size-4" />}
        </InputGroupButton>
      }
    />
  )
}

/** One of a few choices as cards, each with a line that says what it means. */
export function ChoiceCards<T extends string>({
  legend,
  value,
  onChange,
  choices,
  disabled,
}: {
  legend: string
  value: T | null
  onChange: (value: T) => void
  choices: { value: T; words: string; about?: string }[]
  disabled?: boolean
}) {
  return (
    <FieldSet className="gap-0" disabled={disabled}>
      <FieldLegend variant="label" className="mb-[5px]">
        {legend}
      </FieldLegend>
      <RadioGroup value={value} onValueChange={(v) => onChange(v as T)} disabled={disabled} className="gap-1.5" aria-label={legend}>
        {choices.map((c) => (
          <label
            key={c.value}
            className="flex items-start gap-2.5 rounded-lg border px-2.5 py-2 has-data-checked:border-primary has-data-checked:bg-primary/10 has-data-disabled:opacity-60"
          >
            <RadioGroupItem value={c.value} className="mt-0.5" />
            <span className="grid">
              <span className="font-medium">{c.words}</span>
              {c.about && <span className="text-2xs text-muted-foreground">{c.about}</span>}
            </span>
          </label>
        ))}
      </RadioGroup>
    </FieldSet>
  )
}

export function RightField({ value, onChange, disabled }: { value: AccessRight; onChange: (right: AccessRight) => void; disabled?: boolean }) {
  return (
    <ChoiceCards
      legend="Right"
      value={value}
      onChange={onChange}
      disabled={disabled}
      choices={RIGHTS.map((r) => ({ value: r.value, words: r.words, about: r.allows }))}
    />
  )
}
