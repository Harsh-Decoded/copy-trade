// The dialogs that open from the frame: the own password and what is installed.
import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { FolderIcon } from 'lucide-react'
import { AppButton } from '@/components/app/button'
import { AppDialog } from '@/components/app/dialog'
import { PasswordField } from '@/components/app/fields'
import { isTwice, NewPasswordFields, NO_PASSWORD } from '@/components/app/new-password'
import { Refusal } from '@/components/app/note'
import { Loading } from '@/components/app/page'
import { MODE } from '@/components/run/words'
import { useSubmit } from '@/hooks/use-submit'
import { brand } from '@/lib/brand'
import { engine } from '@/lib/engine/api'
import { useCanSave, useMode } from '@/lib/engine/live'
import type { About, Mode } from '@/lib/engine/types'
import { toastFailure } from '@/lib/toast'

export function OwnPasswordDialog({ onClose }: { onClose: () => void }) {
  const [now, setNow] = useState('')
  const [next, setNext] = useState(NO_PASSWORD)
  const { busy, refusal, fields, run } = useSubmit()
  const canSave = useCanSave()
  const ready = canSave && now !== '' && isTwice(next)
  const save = async () => {
    if (ready && (await run(() => engine.changeOwnPassword({ password_now: now, new_password: next.password })))) onClose()
  }
  return (
    <AppDialog
      title="Change your password"
      about="You stay logged in here. Anywhere else you are logged out."
      busy={busy}
      onClose={onClose}
      onSubmit={() => void save()}
      buttons={
        <>
          <AppButton kind="quiet" disabled={busy} onClick={onClose}>
            Cancel
          </AppButton>
          <AppButton type="submit" kind="primary" busy={busy} disabled={!ready}>
            Change password
          </AppButton>
        </>
      }
    >
      <Refusal error={refusal} title="The password was not changed" />
      <PasswordField
        label="Password now"
        value={now}
        onChange={setNow}
        error={fields.password_now}
        autoComplete="current-password"
        autoFocus
      />
      <NewPasswordFields label="New password" value={next} onChange={setNext} error={fields.new_password} />
    </AppDialog>
  )
}

const rows = (about: About, mode: Mode): [string, string][] => [
  ['Version', about.version],
  ['Code', about.commit],
  ['Made on', about.built_at],
  ['Mode', MODE[mode]],
  ['Database', about.database],
  ['Data folder', about.data_folder],
  ['Log folder', about.log_folder],
]

export function AboutDialog({ onClose }: { onClose: () => void }) {
  const about = useQuery({ queryKey: ['about'], queryFn: engine.about })
  const mode = useMode()
  const openLogs = () => void engine.openLogFolder().catch((e: unknown) => toastFailure('The log folder did not open', e))
  return (
    <AppDialog
      title="About this version"
      about={`${brand.product}, trade mirroring`}
      width={520}
      onClose={onClose}
      buttons={
        <>
          <AppButton onClick={openLogs}>
            <FolderIcon />
            Open log folder
          </AppButton>
          <AppButton kind="primary" autoFocus onClick={onClose}>
            Close
          </AppButton>
        </>
      }
    >
      <Refusal error={about.error} title="The version could not be read" />
      {about.isPending && <Loading />}
      {about.data && (
        <dl className="grid grid-cols-[110px_minmax(0,1fr)] gap-x-3 gap-y-1.5">
          {rows(about.data, mode).map(([name, value]) => (
            <div key={name} className="contents">
              <dt className="text-muted-foreground">{name}</dt>
              <dd className="font-mono text-[0.78125rem] wrap-anywhere">{value}</dd>
            </div>
          ))}
        </dl>
      )}
    </AppDialog>
  )
}
