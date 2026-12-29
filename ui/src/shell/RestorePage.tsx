// The second way into an empty app: the backup of another PC, or of this one before it was set up again.
import { useId, useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { FolderIcon } from 'lucide-react'
import { AppButton } from '@/components/app/button'
import { TextField } from '@/components/app/fields'
import { Note, Refusal } from '@/components/app/note'
import { Checkbox } from '@/components/ui/checkbox'
import { fieldsOf, useSubmit } from '@/hooks/use-submit'
import { holdsWords, madeWords } from '@/lib/backups'
import { backupFileQuery, daily } from '@/lib/engine/daily'
import { useCanSave } from '@/lib/engine/live'
import { EntryPage } from './EntryPage'

export function RestorePage({ onBack }: { onBack: () => void }) {
  const canSave = useCanSave()
  const closedId = useId()
  const [file, setFile] = useState('')
  // The file that is read or was read. Another one may be named while a slow PC still answers for the last.
  const [looked, setLooked] = useState('')
  const [isClosed, setIsClosed] = useState(false)
  const look = useQuery(backupFileQuery(looked))
  const browse = useSubmit()
  const restore = useSubmit()
  const backup = looked ? look.data : undefined
  const problem = look.isFetching ? null : look.error
  const fileProblem = fieldsOf(problem).file
  const lookAt = (path: string) => {
    if (path.trim() === '' || (path === looked && look.isFetching)) return
    restore.clear()
    if (path === looked) void look.refetch()
    else setLooked(path)
  }
  const choose = () =>
    void browse.run(async () => {
      const chosen = await daily.chooseBackup()
      if (chosen === null) return
      setFile(chosen)
      lookAt(chosen)
    })
  const ready = canSave && backup !== undefined && !look.isFetching && isClosed
  return (
    <EntryPage
      title="Restore from a backup"
      about="Take the newest file from your second folder, in the folder with the name of the old PC."
      onSubmit={() => ready && void restore.run(() => daily.restoreOnNewPc(file, isClosed))}
    >
      <div className="flex items-start gap-2">
        <TextField
          label="Backup file"
          value={file}
          onChange={(path) => {
            setFile(path)
            setLooked('')
          }}
          onBlur={() => looked !== file && lookAt(file)}
          onKeyDown={(e) => {
            if (e.key !== 'Enter' || backup) return
            e.preventDefault()
            lookAt(file)
          }}
          hint={look.isFetching ? 'The file is being read' : 'Its name begins with mirroring-backup'}
          error={fileProblem ?? restore.fields.file}
          disabled={restore.busy}
        />
        <AppButton className="mt-[23px] h-9" busy={browse.busy} disabled={restore.busy} onClick={choose}>
          <FolderIcon />
          Browse
        </AppButton>
      </div>
      <Refusal error={fileProblem ? null : problem} title="The file could not be read" />
      {backup && (
        <Note tone="info" title={`Backup of ${madeWords(backup)}`}>
          {holdsWords(backup)}
        </Note>
      )}
      <label htmlFor={closedId} className="flex items-start gap-2.5 rounded-[10px] border border-warning bg-warning/14 px-3 py-2.5">
        <Checkbox id={closedId} className="mt-0.5 bg-card" checked={isClosed} disabled={restore.busy} onCheckedChange={setIsClosed} />
        <span>
          <strong className="font-semibold">The app on the old PC is closed for good.</strong>
          <br />
          Two copies would send every order twice.
        </span>
      </label>
      {restore.fields.old_app_is_closed && <p className="text-destructive">{restore.fields.old_app_is_closed}</p>}
      <p className="text-2xs text-muted-foreground">The XTS keys are not in a backup. You type them again after the log in.</p>
      <Refusal error={restore.refusal} title="Nothing was restored" />
      <div className="grid gap-2">
        <AppButton type="submit" kind="primary" size="form" busy={restore.busy} disabled={!ready || restore.busy}>
          Restore and go to the log in
        </AppButton>
        <AppButton kind="quiet" disabled={restore.busy} onClick={onBack}>
          Back to the first page
        </AppButton>
      </div>
    </EntryPage>
  )
}
