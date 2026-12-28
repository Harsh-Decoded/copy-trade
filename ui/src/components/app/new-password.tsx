// A new password typed twice. The rule itself is checked by the engine only; here just that both are the same.
import { useState } from 'react'
import { PASSWORD_HINT, PasswordField } from './fields'

export type NewPassword = { password: string; again: string }

export const NO_PASSWORD: NewPassword = { password: '', again: '' }

/** Both fields are filled and the same. */
export const isTwice = (v: NewPassword): boolean => v.password !== '' && v.password === v.again

export function NewPasswordFields({
  value,
  onChange,
  error,
  label,
  autoFocus,
}: {
  value: NewPassword
  onChange: (value: NewPassword) => void
  error?: string
  /** "Password" or "New password". */
  label: string
  autoFocus?: boolean
}) {
  // While the second one is typed for the first time, "not the same" would come too early.
  const [left, setLeft] = useState(false)
  const differs = value.again !== '' && value.password !== value.again
  const early = !left && value.password.startsWith(value.again)
  return (
    <>
      <PasswordField
        label={label}
        value={value.password}
        onChange={(password) => onChange({ ...value, password })}
        hint={PASSWORD_HINT}
        error={error}
        autoComplete="new-password"
        autoFocus={autoFocus}
      />
      <PasswordField
        label={`${label} again`}
        value={value.again}
        onChange={(again) => onChange({ ...value, again })}
        onBlur={() => setLeft(true)}
        error={differs && !early ? `The two ${label === 'Password' ? '' : 'new '}passwords are not the same.` : undefined}
        autoComplete="new-password"
      />
    </>
  )
}
