// Records as an Excel file: which ones, of which days, TEST or LIVE. The engine writes the file and records who did it.
import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { DownloadIcon } from 'lucide-react'
import { AppButton } from '@/components/app/button'
import { AppDialog } from '@/components/app/dialog'
import { ChoiceCards, TextField, Tick } from '@/components/app/fields'
import { Banner, Refusal } from '@/components/app/note'
import { FieldError } from '@/components/ui/field'
import { useSubmit } from '@/hooks/use-submit'
import { downloadLookQuery, reports, type DownloadDraft } from '@/lib/engine/reports'
import type { Mode } from '@/lib/engine/types'
import { toastDone } from '@/lib/toast'
import { firstDraft, lookWords, missingDays, SHEETS, type Sheet } from './draft'

export function DownloadDialog({ ticked, day, onClose }: { ticked: Sheet[]; day: string; onClose: () => void }) {
  const [draft, setDraft] = useState(() => firstDraft(ticked, day))
  const look = useQuery(downloadLookQuery(draft))
  const { busy, refusal, fields, run, clear } = useSubmit()
  const missing = missingDays(draft)
  const wrong = { ...look.data?.wrong, ...fields, ...missing }
  const isRight = Object.keys(wrong).length === 0
  const set = (part: Partial<DownloadDraft>) => {
    clear()
    setDraft((old) => ({ ...old, ...part }))
  }
  const has = (mode: Mode) => look.data?.modes.includes(mode) ?? mode === 'test'
  const save = async () => {
    let name: string | null = null
    const worked = await run(async () => {
      name = await reports.download(draft)
    })
    // The file window was closed: the choice stays for another try.
    if (!worked || !name) return
    toastDone(`Saved ${name}`)
    onClose()
  }
  return (
    <AppDialog
      title="Download for Excel"
      about="One file with a sheet for each thing you tick. Everyone who can see a page can download it."
      width={520}
      busy={busy}
      onClose={onClose}
      onSubmit={() => void (isRight && save())}
      buttons={
        <>
          <AppButton disabled={busy} onClick={onClose}>
            Cancel
          </AppButton>
          <AppButton type="submit" kind="primary" busy={busy} disabled={!isRight}>
            {!busy && <DownloadIcon />}
            Save as
          </AppButton>
        </>
      }
    >
      <fieldset disabled={busy} className="grid justify-items-start">
        <legend className="sr-only">What goes into the file</legend>
        {SHEETS.map(({ value, words }) => (
          <Tick key={value} words={words} checked={draft[value]} disabled={busy} onChange={(on) => set({ [value]: on })} />
        ))}
        {wrong.what && <FieldError className="text-2xs">{wrong.what}</FieldError>}
      </fieldset>
      <div className="grid grid-cols-2 items-start gap-3">
        <TextField label="From" type="date" value={draft.from} max={look.data?.today} onChange={(from) => set({ from })} error={wrong.from} disabled={busy} />
        <TextField label="To" type="date" value={draft.to} max={look.data?.today} onChange={(to) => set({ to })} hint="At most 366 days" error={wrong.to} disabled={busy} />
      </div>
      <div>
        <ChoiceCards
          legend="TEST or LIVE"
          beside
          value={draft.mode}
          onChange={(mode) => set({ mode })}
          disabled={busy}
          choices={[
            { value: 'test', words: 'TEST', about: has('test') ? 'Pretend orders' : 'No TEST records yet', disabled: !has('test') },
            { value: 'live', words: 'LIVE', about: has('live') ? 'Orders at the broker' : 'No LIVE records yet', disabled: !has('live') },
          ]}
        />
        {wrong.mode && <FieldError className="text-2xs">{wrong.mode}</FieldError>}
      </div>
      <Banner tone="neutral" title={lookWords(look.data)}>
        All rows of these days. The filters of the page do not count.
      </Banner>
      <Refusal error={refusal ?? look.error} title={refusal ? 'No file was saved' : 'The rows could not be counted'} />
    </AppDialog>
  )
}
