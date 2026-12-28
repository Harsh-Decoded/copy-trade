// Opened from the Windows Start menu when no admin can log in: whoever can use this Windows account sets a new password
// for one admin, who then chooses an own one. It is saved in the records with the Windows user.
import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { AppButton } from '@/components/app/button'
import { ChoiceCards } from '@/components/app/fields'
import { isTwice, NewPasswordFields, NO_PASSWORD } from '@/components/app/new-password'
import { Refusal } from '@/components/app/note'
import { Loading } from '@/components/app/page'
import { useSubmit } from '@/hooks/use-submit'
import { engine } from '@/lib/engine/api'
import { useCanSave } from '@/lib/engine/live'
import { EntryPage } from './EntryPage'

export function ResetPage() {
  const admins = useQuery({ queryKey: ['admins-to-reset'], queryFn: engine.adminsToReset })
  const [picked, setPicked] = useState<string | null>(null)
  const [password, setPassword] = useState(NO_PASSWORD)
  const { busy, refusal, fields, run } = useSubmit()
  const canSave = useCanSave()
  const userId = picked ?? (admins.data?.length === 1 ? admins.data[0]!.user_id : null)
  const ready = canSave && userId !== null && isTwice(password)

  const reset = () => {
    if (ready) void run(() => engine.resetAdminPassword({ user_id: userId, password: password.password }))
  }
  return (
    <EntryPage
      title="Reset an admin password"
      about="The admin logs in with this password once and then chooses an own one. The reset is saved in the records with the name of the Windows user."
      onSubmit={reset}
    >
      <Refusal error={refusal ?? admins.error} title="The password was not reset" />
      {admins.isPending && <Loading rows={2} />}
      {admins.data && (
        <ChoiceCards
          legend="Admin"
          value={userId}
          onChange={setPicked}
          choices={admins.data.map((a) => ({ value: a.user_id, words: a.name, about: `User ID ${a.user_id}` }))}
        />
      )}
      <NewPasswordFields label="New password" value={password} onChange={setPassword} error={fields.password} />
      <AppButton type="submit" kind="primary" size="form" busy={busy} disabled={!ready}>
        Reset the password
      </AppButton>
      <AppButton kind="quiet" disabled={busy} onClick={() => void engine.cancelReset()}>
        Cancel
      </AppButton>
    </EntryPage>
  )
}
