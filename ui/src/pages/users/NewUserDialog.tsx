import { useState } from 'react'
import { AppButton } from '@/components/app/button'
import { AppDialog } from '@/components/app/dialog'
import { PASSWORD_HINT, PasswordField, RightField, TextField } from '@/components/app/fields'
import { Refusal } from '@/components/app/note'
import { useSubmit } from '@/hooks/use-submit'
import { engine } from '@/lib/engine/api'
import { useCanSave } from '@/lib/engine/live'
import type { AccessRight } from '@/lib/engine/types'

export function NewUserDialog({ onClose }: { onClose: () => void }) {
  const [userId, setUserId] = useState('')
  const [name, setName] = useState('')
  const [password, setPassword] = useState('')
  const [right, setRight] = useState<AccessRight>('only_look')
  const { busy, refusal, fields, run } = useSubmit()
  const canSave = useCanSave()
  const ready = canSave && userId !== '' && name.trim() !== '' && password !== ''
  const add = async () => {
    if (ready && (await run(() => engine.addUser({ user_id: userId, name, right, password })))) onClose()
  }
  return (
    <AppDialog
      title="New user"
      about="The person chooses an own password at the first log in."
      width={520}
      busy={busy}
      onClose={onClose}
      onSubmit={() => void add()}
      buttons={
        <>
          <AppButton kind="quiet" disabled={busy} onClick={onClose}>
            Cancel
          </AppButton>
          <AppButton type="submit" kind="primary" busy={busy} disabled={!ready}>
            Add user
          </AppButton>
        </>
      }
    >
      <Refusal error={refusal} title="The user was not added" />
      <div className="grid grid-cols-2 items-start gap-3">
        <TextField label="User ID" value={userId} onChange={setUserId} error={fields.user_id} autoFocus />
        <TextField label="Name" value={name} onChange={setName} error={fields.name} />
      </div>
      <PasswordField
        label="First password"
        value={password}
        onChange={setPassword}
        hint={PASSWORD_HINT}
        error={fields.password}
        autoComplete="new-password"
      />
      <RightField value={right} onChange={setRight} />
    </AppDialog>
  )
}
