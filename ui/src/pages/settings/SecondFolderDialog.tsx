// The second place of the backups. The first time it is also the start: the first backup is made at once.
import { useState } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { AppButton } from '@/components/app/button'
import { AppDialog } from '@/components/app/dialog'
import { FolderField } from '@/components/app/folder-field'
import { Note, Refusal } from '@/components/app/note'
import { useSubmit } from '@/hooks/use-submit'
import { backupsQuery, daily, type Backups } from '@/lib/engine/daily'

export function SecondFolderDialog({ view, isFirst, onClose }: { view: Backups; isFirst: boolean; onClose: () => void }) {
  const queries = useQueryClient()
  const [folder, setFolder] = useState(view.second_folder ?? '')
  const { busy, refusal, fields, run } = useSubmit()
  const isChanged = folder.trim() !== (view.second_folder ?? '')
  const save = async () => {
    const saved = await run(async () => {
      const show = (next: Backups) => queries.setQueryData(backupsQuery.queryKey, next)
      // A folder that was saved before a first backup that failed is not saved twice.
      if (isChanged) show(await daily.saveSecondFolder(folder, view.version))
      if (isFirst) show(await daily.backUpNow())
    })
    if (saved) onClose()
  }
  const ready = isFirst || isChanged
  return (
    <AppDialog
      title={isFirst ? 'Set up the backup' : 'Second folder of the backups'}
      about={isFirst ? 'The first backup is made now, then one every day after the report.' : 'Every backup is saved in the data folder of the app and in this one.'}
      width={640}
      busy={busy}
      onClose={onClose}
      onSubmit={() => ready && void save()}
      buttons={
        <>
          <AppButton disabled={busy} onClick={onClose}>
            Cancel
          </AppButton>
          <AppButton type="submit" kind="primary" busy={busy} disabled={!ready}>
            {isFirst ? 'Save and back up now' : 'Save'}
          </AppButton>
        </>
      }
    >
      <FolderField label="Second folder" value={folder} onChange={setFolder} hint="Best on another PC or another disk. The app makes a folder with the name of the main PC in it. Empty: only on the main PC" error={fields.folder} disabled={busy} />
      <Note tone="info" title="A backup has no password">
        Anyone who can open the folder can read client names, codes, orders and results. Choose one that only the office can open.
      </Note>
      <Refusal error={refusal} />
    </AppDialog>
  )
}
