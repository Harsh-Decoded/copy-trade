import { useState } from 'react'
import { AppButton } from '@/components/app/button'
import { TextField, USER_ID_HINT } from '@/components/app/fields'
import { isTwice, NewPasswordFields, NO_PASSWORD } from '@/components/app/new-password'
import { Refusal } from '@/components/app/note'
import { useSubmit } from '@/hooks/use-submit'
import { engine } from '@/lib/engine/api'
import { useCanSave } from '@/lib/engine/live'
import { EntryPage } from './EntryPage'

export function FirstAdminPage() {
  const [userId, setUserId] = useState('')
  const [name, setName] = useState('')
  const [password, setPassword] = useState(NO_PASSWORD)
  const { busy, refusal, fields, run } = useSubmit()
  const canSave = useCanSave()
  const ready = canSave && userId !== '' && name.trim() !== '' && isTwice(password)

  const create = () => {
    if (ready) void run(() => engine.createFirstAdmin({ user_id: userId, name, password: password.password }))
  }
  return (
    <EntryPage
      title="Create the first admin"
      about="This is asked once, on the main PC. The admin then adds the other users."
      onSubmit={create}
    >
      <Refusal error={refusal} title="The admin was not created" />
      <TextField label="User ID" value={userId} onChange={setUserId} hint={USER_ID_HINT} error={fields.user_id} autoFocus />
      <TextField label="Name" value={name} onChange={setName} error={fields.name} />
      <NewPasswordFields label="Password" value={password} onChange={setPassword} error={fields.password} />
      <AppButton type="submit" kind="primary" size="form" busy={busy} disabled={!ready}>
        Create admin and log in
      </AppButton>
    </EntryPage>
  )
}
