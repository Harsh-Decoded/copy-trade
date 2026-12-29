import { useState } from 'react'
import { useNavigate } from '@tanstack/react-router'
import { AppButton } from '@/components/app/button'
import { TextField, USER_ID_HINT } from '@/components/app/fields'
import { isTwice, NewPasswordFields, NO_PASSWORD } from '@/components/app/new-password'
import { Refusal } from '@/components/app/note'
import { useSubmit } from '@/hooks/use-submit'
import { engine } from '@/lib/engine/api'
import { useCanSave } from '@/lib/engine/live'
import { EntryPage } from './EntryPage'

export function FirstAdminPage({ onRestore, onConnect }: { onRestore: () => void; onConnect: () => void }) {
  const [userId, setUserId] = useState('')
  const [name, setName] = useState('')
  const [password, setPassword] = useState(NO_PASSWORD)
  const { busy, refusal, fields, run } = useSubmit()
  const navigate = useNavigate()
  const canSave = useCanSave()
  const ready = canSave && userId !== '' && name.trim() !== '' && isTwice(password)

  const create = async () => {
    if (!ready || !(await run(() => engine.createFirstAdmin({ user_id: userId, name, password: password.password })))) return
    // Nothing is set up yet, so the first page is not an empty Dashboard.
    void navigate({ to: '/guide', replace: true })
  }
  return (
    <EntryPage
      title="Create the first admin"
      about="This is asked once, on the main PC. The admin then adds the other users."
      onSubmit={() => void create()}
    >
      <Refusal error={refusal} title="The admin was not created" />
      <TextField label="User ID" value={userId} onChange={setUserId} hint={USER_ID_HINT} error={fields.user_id} autoFocus />
      <TextField label="Name" value={name} onChange={setName} error={fields.name} />
      <NewPasswordFields label="Password" value={password} onChange={setPassword} error={fields.password} />
      <AppButton type="submit" kind="primary" size="form" busy={busy} disabled={!ready}>
        Create admin and log in
      </AppButton>
      <div className="flex items-center gap-2.5 text-muted-foreground before:flex-1 before:border-t after:flex-1 after:border-t">or</div>
      <div className="grid gap-1.5">
        <AppButton size="form" disabled={busy} onClick={onRestore}>
          Restore from a backup
        </AppButton>
        <p className="text-2xs text-muted-foreground">If the app ran on another PC before, or this PC was set up again.</p>
      </div>
      <div className="grid gap-1.5">
        <AppButton size="form" disabled={busy} onClick={onConnect}>
          This is an office PC
        </AppButton>
        <p className="text-2xs text-muted-foreground">If the app already runs on the main PC, and people should also use it from here.</p>
      </div>
    </EntryPage>
  )
}
