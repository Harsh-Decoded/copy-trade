// The question before a restore on the same PC. When it is done the engine starts again and the window shows the log in.
import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { AppButton } from '@/components/app/button'
import { AppDialog } from '@/components/app/dialog'
import { PasswordField } from '@/components/app/fields'
import { Banner, Refusal } from '@/components/app/note'
import { useSubmit } from '@/hooks/use-submit'
import { holdsWords, madeWords } from '@/lib/backups'
import { backupsQuery, daily, type Backup } from '@/lib/engine/daily'
import { useMe } from '@/lib/engine/live'
import { fmtDate } from '@/lib/format'

export function RestoreDialog({ backup, onClose }: { backup: Backup; onClose: () => void }) {
  const me = useMe()
  const [password, setPassword] = useState('')
  const { busy, refusal, fields, run } = useSubmit()
  // Someone may start or stop mirroring while this window is open.
  const notNow = useQuery({ ...backupsQuery, refetchOnMount: 'always', refetchInterval: 3000 }).data?.not_now
  const restore = () => password && !notNow && void run(() => daily.restore(backup.name, password))
  return (
    <AppDialog
      title={`Restore the backup of ${madeWords(backup)}?`}
      about={holdsWords(backup)}
      width={640}
      busy={busy}
      onClose={onClose}
      onSubmit={restore}
      buttons={
        <>
          <AppButton disabled={busy} onClick={onClose}>
            Cancel
          </AppButton>
          <AppButton type="submit" kind="danger" busy={busy} disabled={!password || !!notNow}>
            Restore this backup
          </AppButton>
        </>
      }
    >
      {notNow && (
        <Banner tone="warning" title="Not now">
          {notNow}
        </Banner>
      )}
      <div>
        <h3 className="font-medium">What happens</h3>
        <ul className="list-disc pl-5">
          <li>The state of now is backed up first, so this can be turned back.</li>
          <li>The app then has the users, clients and settings of {fmtDate(backup.made_at)}. What was done since then is only in the backup of now.</li>
          <li>Everybody is logged out and logs in with the password of that day.</li>
          <li>Mirroring is stopped. Trades of the master since then are counted, not mirrored.</li>
          <li>The app is in TEST. Only when clients held something in LIVE at that time it stays in LIVE: compare the positions with the broker then, on the page Positions, before you start.</li>
        </ul>
      </div>
      <PasswordField label="Your own password" value={password} onChange={setPassword} hint={`You are ${me.name}`} error={fields.password_now} disabled={busy} autoFocus />
      <Refusal error={refusal} title="Nothing was restored" />
    </AppDialog>
  )
}
