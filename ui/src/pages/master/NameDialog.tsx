// Adds a master, or gives one another name. Delete is here too: only a master without clients can go.
import { useState } from 'react'
import { AppButton } from '@/components/app/button'
import { AppDialog, AskDialog } from '@/components/app/dialog'
import { TextField } from '@/components/app/fields'
import { Refusal } from '@/components/app/note'
import { useSubmit } from '@/hooks/use-submit'
import { engine } from '@/lib/engine/api'
import { useCanSave } from '@/lib/engine/live'
import type { MasterView } from '@/lib/engine/types'

export function NameDialog({ master, onSaved, onClose }: { master?: MasterView; onSaved: (id: number) => void; onClose: () => void }) {
  const canSave = useCanSave()
  // What the person saw when the dialog opened.
  const [seen] = useState(master)
  const [name, setName] = useState(seen?.name ?? '')
  const [isDeleting, setIsDeleting] = useState(false)
  const { busy, refusal, fields, run } = useSubmit()
  const maySave = canSave && name.trim() !== '' && name !== seen?.name
  const save = async () => {
    if (await run(async () => onSaved(await engine.saveMasterName({ id: seen?.id ?? null, name, version: seen?.version ?? null })))) onClose()
  }
  if (seen && isDeleting) {
    return (
      <AskDialog
        title={`Delete the master ${seen.name}?`}
        about="The app no longer reads its trades."
        action="Delete the master"
        onAction={async () => {
          await engine.deleteMaster(seen.id, seen.version)
          onClose()
        }}
        onClose={() => setIsDeleting(false)}
      >
        <ul className="flex list-disc flex-col gap-[3px] pl-[18px]">
          <li>Its clients must follow another master first.</li>
          <li>{seen.account ? 'Its account at the broker is not touched.' : 'Its trade files are not touched.'}</li>
          <li>All earlier records stay.</li>
        </ul>
      </AskDialog>
    )
  }
  return (
    <AppDialog
      title={seen ? `Change the master ${seen.name}` : 'Add a master'}
      about="Each master has its own trades and its own clients."
      busy={busy}
      onClose={onClose}
      onSubmit={() => maySave && void save()}
      buttons={
        <>
          {seen && (
            <AppButton kind="danger" className="mr-auto" disabled={!canSave || busy} onClick={() => setIsDeleting(true)}>
              Delete
            </AppButton>
          )}
          <AppButton kind="quiet" disabled={busy} onClick={onClose}>
            Cancel
          </AppButton>
          <AppButton type="submit" kind="primary" busy={busy} disabled={!maySave}>
            {seen ? 'Save' : 'Add master'}
          </AppButton>
        </>
      }
    >
      <TextField label="Name" value={name} onChange={setName} hint="As your office calls this account" error={fields.name} autoFocus />
      <Refusal error={refusal} title={seen ? 'The master was not changed' : 'The master was not added'} />
    </AppDialog>
  )
}
