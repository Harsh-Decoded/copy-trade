// The first log in with a password from an admin: the person chooses an own one before anything else opens.
import { useState } from 'react'
import { AppButton } from '@/components/app/button'
import { PasswordField } from '@/components/app/fields'
import { isTwice, NewPasswordFields, NO_PASSWORD } from '@/components/app/new-password'
import { Refusal } from '@/components/app/note'
import { useSubmit } from '@/hooks/use-submit'
import { engine } from '@/lib/engine/api'
import { useCanSave } from '@/lib/engine/live'
import type { Me } from '@/lib/engine/types'
import { EntryPage } from './EntryPage'

export function OwnPasswordPage({ me }: { me: Me }) {
  const [now, setNow] = useState('')
  const [next, setNext] = useState(NO_PASSWORD)
  const { busy, refusal, fields, run } = useSubmit()
  const canSave = useCanSave()
  const ready = canSave && now !== '' && isTwice(next)

  const save = () => {
    if (ready) void run(() => engine.changeOwnPassword({ password_now: now, new_password: next.password }))
  }
  return (
    <EntryPage
      title="Choose your own password"
      about={`${me.name}, the password you logged in with came from an admin and works only once.`}
      onSubmit={save}
    >
      <Refusal error={refusal} title="The password was not saved" />
      <PasswordField
        label="Password from the admin"
        value={now}
        onChange={setNow}
        error={fields.password_now}
        autoComplete="current-password"
        autoFocus
      />
      <NewPasswordFields label="New password" value={next} onChange={setNext} error={fields.new_password} />
      <AppButton type="submit" kind="primary" size="form" busy={busy} disabled={!ready}>
        Save and open the app
      </AppButton>
      <AppButton kind="quiet" disabled={busy} onClick={() => void engine.logOut()}>
        Log out
      </AppButton>
    </EntryPage>
  )
}
