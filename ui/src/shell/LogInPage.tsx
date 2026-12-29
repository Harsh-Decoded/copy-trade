import { useState } from 'react'
import { AppButton } from '@/components/app/button'
import { PasswordField, TextField } from '@/components/app/fields'
import { Note, Refusal } from '@/components/app/note'
import { useNow } from '@/hooks/use-now'
import { useSubmit } from '@/hooks/use-submit'
import { brand } from '@/lib/brand'
import { engine, EngineError } from '@/lib/engine/api'
import { useCanSave, useOffice } from '@/lib/engine/live'
import type { EndReason } from '@/lib/engine/types'
import { ENDED } from '@/lib/engine/words'
import { fmtHm, toMs } from '@/lib/format'
import { EntryPage } from './EntryPage'
import { ChangeConnectionPage } from './NoMainPcPage'

function Forgot() {
  return (
    <div className="rounded-lg border bg-muted px-3.5 py-3">
      <strong className="font-medium">Forgot your password?</strong>
      <div className="mt-0.5 text-muted-foreground">
        An admin sets a new one on the Users page. If no admin can log in, open “Reset {brand.product} admin password” from the Windows
        Start menu of the main PC.
      </div>
    </div>
  )
}

export function LogInPage({ ended }: { ended: EndReason | null }) {
  const [userId, setUserId] = useState('')
  const [password, setPassword] = useState('')
  const [forgot, setForgot] = useState(false)
  const office = useOffice()
  const [isChanging, setIsChanging] = useState(false)
  const { busy, refusal, run, clear } = useSubmit()
  const canSave = useCanSave()
  const now = useNow(1000)

  const problem = refusal instanceof EngineError ? refusal.problem : null
  const lockedUntil = problem?.locked_until && toMs(problem.locked_until) > now ? problem.locked_until : null
  const wrong = problem?.code === 'login.wrong' ? problem.detail : undefined
  const other = problem?.code === 'login.locked' || wrong ? null : refusal
  const filled = userId.trim() !== '' && password !== ''

  const logIn = async () => {
    if (!filled || !canSave || lockedUntil) return
    if (!(await run(() => engine.logIn({ user_id: userId, password })))) setPassword('')
  }
  if (office && isChanging) return <ChangeConnectionPage pc={office} onBack={() => setIsChanging(false)} />
  return (
    <EntryPage title="Log in" about="Mirroring goes on as set, also when nobody is logged in." onSubmit={() => void logIn()}>
      {ended && !refusal && (
        <Note tone="info" title="Logged out">
          {ENDED[ended]}
        </Note>
      )}
      {problem && lockedUntil && (
        <Note tone="bad" title={`Locked until ${fmtHm(lockedUntil)} IST`}>
          {problem.detail}
        </Note>
      )}
      <Refusal error={other} title="You are not logged in" />
      <TextField
        label="User ID"
        value={userId}
        autoFocus
        autoComplete="username"
        onChange={(v) => {
          setUserId(v)
          clear()
        }}
      />
      <PasswordField label="Password" value={password} onChange={setPassword} error={wrong} autoComplete="current-password" />
      <AppButton type="submit" kind="primary" size="form" busy={busy} disabled={!canSave || lockedUntil !== null}>
        Log in
      </AppButton>
      {forgot || wrong ? (
        <Forgot />
      ) : (
        <button type="button" className="self-start text-primary hover:underline" onClick={() => setForgot(true)}>
          Forgot your password?
        </button>
      )}
      {office && (
        <button type="button" className="self-start text-primary hover:underline" onClick={() => setIsChanging(true)}>
          Change the connection of this PC
        </button>
      )}
    </EntryPage>
  )
}
