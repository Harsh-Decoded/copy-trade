// The same day from XTS and from the XTS files of the dealer software: both must give the same trades.
import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { FolderIcon } from 'lucide-react'
import { AppButton } from '@/components/app/button'
import { AppDialog } from '@/components/app/dialog'
import { TextField } from '@/components/app/fields'
import { Banner, Refusal } from '@/components/app/note'
import { Num, Units } from '@/components/app/numbers'
import { Panel } from '@/components/app/page'
import { DataTable, type Column } from '@/components/app/table'
import { useSubmit } from '@/hooks/use-submit'
import { accountSource, type FilesCompared, type SegmentCompared } from '@/lib/engine/account-source'
import { engine } from '@/lib/engine/api'
import { useCanSave } from '@/lib/engine/live'
import { mastersQuery } from '@/lib/engine/queries'
import { fmtClock, fmtDay } from '@/lib/format'
import { toastFailure } from '@/lib/toast'
import { useChosenMaster } from '../chosen'
import { TradeTable } from './TradeTable'
import { filesSummary, knownFolder } from './words'

const differs = (value: number) => <Num className={value > 0 ? 'text-warning' : ''}>{value.toLocaleString('en-IN')}</Num>

const SEGMENT_COLUMNS: Column<SegmentCompared>[] = [
  {
    id: 'segment',
    head: 'Segment',
    cell: (s) => (
      <>
        {s.name}
        {s.problem && <div className="text-2xs whitespace-normal text-muted-foreground">{s.problem}</div>}
      </>
    ),
  },
  { id: 'files', head: 'In the files', right: true, cell: (s) => !s.problem && <Units n={s.in_files} /> },
  { id: 'xts', head: 'At XTS', right: true, cell: (s) => <Units n={s.at_broker} /> },
  { id: 'both', head: 'In both', right: true, cell: (s) => !s.problem && <Units n={s.in_both} /> },
  { id: 'only_files', head: 'Only in the files', right: true, cell: (s) => !s.problem && differs(s.only_files) },
  { id: 'only_xts', head: 'Only at XTS', right: true, cell: (s) => !s.problem && differs(s.only_account) },
  { id: 'different', head: 'Other numbers', right: true, cell: (s) => !s.problem && differs(s.different) },
]

function Result({ compared }: { compared: FilesCompared }) {
  const { tone, title, text } = filesSummary(compared)
  return (
    <>
      <Banner tone={tone} title={title}>
        {text}
      </Banner>
      <Panel aria-label="The day by segment">
        <DataTable label="The day by segment" columns={SEGMENT_COLUMNS} rows={compared.segments} rowKey={(s) => s.segment} minWidth={680} />
      </Panel>
      {compared.only_account.length > 0 && <TradeTable title="Only at XTS" trades={compared.only_account} />}
      {compared.only_files.length > 0 && <TradeTable title="Only in the files" trades={compared.only_files} />}
      {compared.different.length > 0 && (
        <>
          <TradeTable title="Other numbers: at XTS" trades={compared.different.map((d) => d.account)} />
          <TradeTable title="Other numbers: in the files" trades={compared.different.map((d) => d.files)} />
        </>
      )}
    </>
  )
}

export function FilesDialog({ account, onClose }: { account: string; onClose: () => void }) {
  const master = useChosenMaster()
  const canSave = useCanSave()
  const masters = useQuery(mastersQuery).data?.masters ?? []
  const [folder, setFolder] = useState(() => knownFolder(masters))
  const [compared, setCompared] = useState<FilesCompared | null>(null)
  const { busy, refusal, fields, run } = useSubmit()
  const compare = () => run(async () => setCompared(await accountSource.compareFiles(master, folder)))
  const choose = async () => {
    try {
      const picked = await engine.chooseMasterFolder(folder)
      if (picked !== null) setFolder(picked)
    } catch (e) {
      toastFailure('The folder window did not open', e)
    }
  }
  return (
    <AppDialog
      title="Compare with the XTS files"
      about={compared ? `Account ${compared.account}, ${fmtDay(compared.day)}, read at ${fmtClock(compared.at)}.` : `The trades of ${account} today, from XTS and from the trade files of the dealer software.`}
      width={780}
      busy={busy}
      onClose={onClose}
      onSubmit={() => canSave && void compare()}
      buttons={
        <>
          <AppButton kind="quiet" disabled={busy} onClick={onClose}>
            Close
          </AppButton>
          <AppButton type="submit" kind="primary" busy={busy} disabled={!canSave || folder.trim() === ''}>
            {compared ? 'Compare again' : 'Compare'}
          </AppButton>
        </>
      }
    >
      {/* A log in that is out has no field here. */}
      <Refusal error={refusal ?? fields.log_in_id} title="Nothing was compared" />
      <div className="grid grid-cols-[minmax(0,1fr)_auto] items-start gap-2">
        <TextField label="Folder" value={folder} onChange={setFolder} hint="The folder that holds the folders of each segment" error={fields.folder} autoFocus={folder === ''} />
        <AppButton className="mt-[23px] h-9" onClick={() => void choose()}>
          <FolderIcon />
          Choose
        </AppButton>
      </div>
      {compared && <Result compared={compared} />}
      <p className="text-2xs text-muted-foreground">The files may be a little behind: compare again in a few seconds. Comparing changes nothing.</p>
    </AppDialog>
  )
}
