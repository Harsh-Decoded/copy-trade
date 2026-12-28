// Everything an admin does with one user. What the admin saw travels with the change, so a change made meanwhile by
// another admin is never written over: the engine refuses, and the dialog then shows the new values.
import { useState } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { KeyRoundIcon, LockIcon, LogOutIcon } from 'lucide-react'
import { AppButton } from '@/components/app/button'
import { AppDialog, AskDialog } from '@/components/app/dialog'
import { PASSWORD_HINT, PasswordField, RightField, TextField } from '@/components/app/fields'
import { Refusal } from '@/components/app/note'
import { useNow } from '@/hooks/use-now'
import { useSubmit } from '@/hooks/use-submit'
import { engine, EngineError } from '@/lib/engine/api'
import { useCanSave } from '@/lib/engine/live'
import { usersQuery } from '@/lib/engine/queries'
import type { UserChange, UserView } from '@/lib/engine/types'
import { isLocked } from '@/lib/engine/words'

function SetPasswordDialog({ user, onSet, onClose }: { user: UserView; onSet: (password: string) => Promise<unknown>; onClose: () => void }) {
  const [password, setPassword] = useState('')
  const { busy, refusal, fields, run } = useSubmit()
  const canSave = useCanSave()
  const set = async () => {
    if (canSave && password !== '') await run(() => onSet(password))
  }
  return (
    <AppDialog
      title="Set a new password"
      about={`${user.name} is logged out and chooses an own password at the next log in.`}
      busy={busy}
      onClose={onClose}
      onSubmit={() => void set()}
      buttons={
        <>
          <AppButton kind="quiet" disabled={busy} onClick={onClose}>
            Cancel
          </AppButton>
          <AppButton type="submit" kind="primary" busy={busy} disabled={!canSave || password === ''}>
            Set password
          </AppButton>
        </>
      }
    >
      <Refusal error={refusal} title="The password was not set" />
      <PasswordField
        label="First password"
        value={password}
        onChange={setPassword}
        hint={PASSWORD_HINT}
        error={fields.password}
        autoComplete="new-password"
        autoFocus
      />
    </AppDialog>
  )
}

export function ChangeUserDialog({ user, onClose }: { user: UserView; onClose: () => void }) {
  // The values the dialog opened with, not the list's newest: a change by someone else must not slip in unseen.
  const [seen, setSeen] = useState(user)
  const [name, setName] = useState(user.name)
  const [right, setRight] = useState(user.right)
  const [step, setStep] = useState<'values' | 'password' | 'switch_off' | 'delete'>('values')
  const { busy, refusal, fields, run } = useSubmit()
  const client = useQueryClient()
  const canSave = useCanSave()
  const now = useNow(1000)

  const send = async (change: UserChange) => {
    try {
      await engine.changeUser({ user_id: seen.user_id, version: seen.version }, change)
    } catch (e) {
      if (e instanceof EngineError && e.problem.code === 'users.changed_meanwhile') {
        const list = await client.fetchQuery({ ...usersQuery, staleTime: 0 })
        const newest = list.find((u) => u.user_id === seen.user_id)
        if (newest) {
          setSeen(newest)
          setName(newest.name)
          setRight(newest.right)
        }
      }
      throw e
    }
    onClose()
  }
  const edited = name !== seen.name || right !== seen.right
  const back = () => setStep('values')
  if (step === 'password') {
    return <SetPasswordDialog user={seen} onSet={(password) => send({ kind: 'password', password })} onClose={back} />
  }
  if (step === 'switch_off') {
    return (
      <AskDialog
        title={`Switch off ${seen.user_id}?`}
        about={`${seen.name} is logged out at once and cannot log in until an admin switches the user on again.`}
        action="Switch off"
        onAction={() => send({ kind: 'switch_off' })}
        onClose={back}
      />
    )
  }
  if (step === 'delete') {
    return (
      <AskDialog
        title={`Delete ${seen.user_id}?`}
        about={`${seen.name} is logged out at once. This cannot be undone, and the user ID cannot be used again. Earlier actions stay in the records with the name.`}
        action="Delete user"
        onAction={() => send({ kind: 'delete' })}
        onClose={back}
      />
    )
  }
  // An action closes the dialog, so typed values would be lost without a word.
  const off = !canSave || busy || edited
  const why = edited ? 'Save or cancel your changes first' : undefined
  const save = () => {
    if (canSave && edited && name.trim() !== '') void run(() => send({ kind: 'values', name, right }))
  }
  return (
    <AppDialog
      title={seen.name}
      about={`User ID ${seen.user_id}. A new right or password logs the person out.`}
      width={520}
      busy={busy}
      onClose={onClose}
      onSubmit={save}
      buttons={
        <>
          <AppButton kind="quiet" disabled={busy} onClick={onClose}>
            Cancel
          </AppButton>
          <AppButton type="submit" kind="primary" busy={busy} disabled={!canSave || !edited || name.trim() === ''}>
            Save
          </AppButton>
        </>
      }
    >
      <Refusal error={refusal} />
      <TextField label="Name" value={name} onChange={setName} error={fields.name} autoFocus />
      <RightField value={right} onChange={setRight} />
      <div className="flex flex-wrap gap-2">
        <AppButton disabled={off} title={why} onClick={() => setStep('password')}>
          <KeyRoundIcon />
          Set a new password
        </AppButton>
        <AppButton disabled={off} title={why} onClick={() => void run(() => send({ kind: 'log_out' }))}>
          <LogOutIcon />
          Log out now
        </AppButton>
        {isLocked(seen, now) && (
          <AppButton disabled={off} title={why} onClick={() => void run(() => send({ kind: 'unlock' }))}>
            <LockIcon />
            Unlock
          </AppButton>
        )}
      </div>
      <div className="flex flex-wrap items-center gap-2 border-t pt-3.5">
        {seen.state === 'on' ? (
          <AppButton kind="danger" disabled={off} title={why} onClick={() => setStep('switch_off')}>
            Switch off
          </AppButton>
        ) : (
          <AppButton disabled={off} title={why} onClick={() => void run(() => send({ kind: 'switch_on' }))}>
            Switch on
          </AppButton>
        )}
        <AppButton kind="danger" disabled={off} title={why} onClick={() => setStep('delete')}>
          Delete user
        </AppButton>
        <span className="flex-[1_1_200px] text-2xs text-muted-foreground">
          Earlier actions of a deleted user stay in the records with the name.
        </span>
      </div>
    </AppDialog>
  )
}
