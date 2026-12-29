// What each row of a client list would do, before anything is saved.
import { useEffect, useEffectEvent, useState } from 'react'
import { StateBadge, type Tone } from '@/components/app/badges'
import { AppButton } from '@/components/app/button'
import { AppDialog } from '@/components/app/dialog'
import { Banner, Refusal } from '@/components/app/note'
import { Num } from '@/components/app/numbers'
import { Loading } from '@/components/app/page'
import { DataTable, type Column } from '@/components/app/table'
import { useSubmit } from '@/hooks/use-submit'
import { engine } from '@/lib/engine/api'
import type { ClientListCheck, ClientRow, ClientRowKind } from '@/lib/engine/types'
import { count, fmtClock } from '@/lib/format'
import { toastDone } from '@/lib/toast'
import { checkWords } from './client-list'

const KIND: Record<ClientRowKind, { tone: Tone; words: string }> = {
  new: { tone: 'ok', words: 'New' },
  changed: { tone: 'warning', words: 'Changed' },
  same: { tone: 'neutral', words: 'Same' },
  fault: { tone: 'bad', words: 'Fault' },
}

const COLUMNS: Column<ClientRow>[] = [
  { id: 'row', head: 'Row', right: true, width: '56px', cell: (row) => <Num>{row.number}</Num> },
  {
    id: 'client',
    head: 'Client',
    width: '200px',
    cell: (row) => (
      <div>
        <strong className="font-medium">{row.name || 'No name'}</strong>
        <div className="text-2xs leading-4 text-muted-foreground">{row.account || 'No code'}</div>
      </div>
    ),
  },
  { id: 'what', head: 'What', width: '92px', cell: (row) => <StateBadge tone={KIND[row.kind].tone}>{KIND[row.kind].words}</StateBadge> },
  {
    id: 'details',
    head: 'Details',
    cell: (row) =>
      row.details.length === 0 ? (
        <span className="text-muted-foreground">Nothing</span>
      ) : (
        <ul className={row.kind === 'fault' ? 'text-destructive' : undefined}>
          {row.details.map((words) => (
            <li key={words}>{words}</li>
          ))}
        </ul>
      ),
  },
]

/** The file that is chosen and checked now, and what the last one would do. */
function useCheck(first: Promise<ClientListCheck | null>, onNoFile: () => void) {
  const [reading, setReading] = useState<Promise<ClientListCheck | null> | null>(first)
  const [check, setCheck] = useState<ClientListCheck | null>(null)
  const [refusal, setRefusal] = useState<unknown>(null)
  const noFile = useEffectEvent(onNoFile)
  useEffect(() => {
    if (!reading) return
    let isWanted = true
    reading
      .then(
        (read) => {
          if (!isWanted) return
          if (read) setCheck(read)
          else noFile()
        },
        (e: unknown) => isWanted && setRefusal(e),
      )
      .finally(() => isWanted && setReading(null))
    return () => {
      isWanted = false
    }
  }, [reading])
  const again = () => {
    setRefusal(null)
    setReading(engine.checkClientList())
  }
  return { isReading: reading !== null, check, refusal, again }
}

/** `first` is the check of the file that the person chooses in the window of Windows. */
export function ClientListDialog({ first, onClose }: { first: Promise<ClientListCheck | null>; onClose: () => void }) {
  const { isReading, check, refusal, again } = useCheck(first, () => !check && onClose())
  const saving = useSubmit()
  const words = check && checkWords(check)
  const busy = isReading || saving.busy
  const cancel = () => {
    // A check that still asks the broker stops; nobody waits for the answer.
    void engine.cancelClientList().catch(() => {})
    onClose()
  }
  const chooseAgain = () => {
    saving.clear()
    again()
  }
  const save = async () => {
    if (!check?.id || !words) return
    const { id, file } = check
    if (await saving.run(() => engine.loadClientList(id))) {
      toastDone(`Saved ${count(words.toSave, 'client')} from ${file}`)
      onClose()
    }
  }
  return (
    <AppDialog
      title="Load the client list"
      about={check ? `${check.file}, read at ${fmtClock(check.read_at)}. Nothing is saved yet.` : 'The app first shows what each row would do. Nothing is saved before that.'}
      width={780}
      busy={saving.busy}
      onClose={cancel}
      onSubmit={() => void save()}
      buttons={
        <>
          <AppButton disabled={saving.busy} onClick={cancel}>
            Cancel
          </AppButton>
          <AppButton kind={check?.id ? 'outline' : 'primary'} busy={isReading} disabled={busy} onClick={chooseAgain}>
            Choose the file again
          </AppButton>
          <AppButton type="submit" kind={check?.id ? 'primary' : 'outline'} busy={saving.busy} disabled={busy || !check?.id}>
            {check?.id && words ? `Save ${count(words.toSave, 'client')}` : 'Save'}
          </AppButton>
        </>
      }
    >
      {isReading && (
        <p role="status" className="text-muted-foreground">
          Choose the file, then the app reads it. The broker is asked about each new code, which takes a second or more for each.
        </p>
      )}
      {isReading && !check && (
        <div className="overflow-hidden rounded-lg border">
          <Loading />
        </div>
      )}
      {check && words && (
        <>
          <div className="max-h-[48dvh] overflow-auto rounded-lg border">
            <DataTable label="What each row would do" columns={COLUMNS} rows={check.rows} rowKey={(row) => row.number} minWidth={660} />
          </div>
          <Banner tone={words.tone} title={words.title}>
            {words.text}
          </Banner>
        </>
      )}
      <Refusal error={refusal} title="The file was not read" />
      <Refusal error={saving.refusal} title="Nothing was saved" />
    </AppDialog>
  )
}
