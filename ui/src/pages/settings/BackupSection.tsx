// Settings, Backup: when and where the app saves itself, every backup with its test, and the way back.
import { useState, type ReactNode } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { StateBadge } from '@/components/app/badges'
import { AppButton } from '@/components/app/button'
import { Banner, Refusal } from '@/components/app/note'
import { Num } from '@/components/app/numbers'
import { Loading } from '@/components/app/page'
import { DataTable, type Column } from '@/components/app/table'
import { useSubmit } from '@/hooks/use-submit'
import { useToday } from '@/hooks/use-today'
import { backupProblem, contentWords, madeWords, reasonWords, secondWords } from '@/lib/backups'
import { backupsQuery, daily, type Backup, type Backups } from '@/lib/engine/daily'
import { useCanSave, useMe, useOffice } from '@/lib/engine/live'
import { count, fmtDate, fmtTime } from '@/lib/format'
import { fileSize } from '@/lib/size'
import { toastFailure } from '@/lib/toast'
import { cn } from '@/lib/utils'
import { HeadButtons, Hint } from './parts'
import { RestoreDialog } from './RestoreDialog'
import { SecondFolderDialog } from './SecondFolderDialog'

export function BackupSection() {
  const view = useQuery(backupsQuery)
  // The list and an open window stay when a later look fails.
  if (!view.data) return view.error ? <div className="p-4"><Refusal error={view.error} title="The backups could not be read" onRetry={() => void view.refetch()} /></div> : <Loading />
  return <All view={view.data} />
}

type Open = { dialog: 'second'; first: boolean } | { dialog: 'restore'; backup: Backup }

function All({ view }: { view: Backups }) {
  const queries = useQueryClient()
  const may = useMe().may
  const canSave = useCanSave()
  const today = useToday()
  const [open, setOpen] = useState<Open | null>(null)
  const { busy, run } = useSubmit()
  const isMainPc = useOffice() === null
  const [maySet, mayBackUp] = [may.includes('change_settings'), may.includes('daily_work')]
  const off = busy || view.doing !== null || !canSave
  const act = (what: () => Promise<Backups>, failed: string) =>
    void run(async () => {
      await what()
        .then((next) => queries.setQueryData(backupsQuery.queryKey, next))
        .catch((e: unknown) => toastFailure(failed, e))
      await queries.invalidateQueries({ queryKey: backupsQuery.queryKey })
    })
  const backUp = () => act(daily.backUpNow, 'No backup was made')
  const isEmpty = view.backups.length === 0
  const problem = backupProblem(view, today)
  return (
    <>
      {mayBackUp && !isEmpty && (
        <HeadButtons>
          <AppButton kind="primary" busy={busy || view.doing === 'backup'} disabled={off} onClick={backUp}>
            Back up now
          </AppButton>
        </HeadButtons>
      )}
      {problem && (
        <div className="border-b p-3.5">
          <Banner
            tone={problem.tone}
            title={problem.title}
            end={
              mayBackUp && (
                <AppButton size="small" disabled={off} onClick={problem.about === 'second' ? () => act(daily.trySecondFolder, 'The second folder was not tried') : backUp}>
                  Try now
                </AppButton>
              )
            }
          >
            {problem.text}
          </Banner>
        </div>
      )}
      {isEmpty ? (
        <div className="flex flex-col items-center gap-2.5 px-5 py-14 text-center">
          <h2 className="text-base font-semibold">{view.doing === 'backup' ? 'The first backup is being made' : 'No backup yet'}</h2>
          <p className="max-w-[480px] text-muted-foreground">
            If the main PC breaks, all clients, settings and records are lost. Choose a second folder on another PC or another disk. The app makes a backup every day at {view.every_day_at} IST.
          </p>
          {maySet && (
            <AppButton kind="primary" className="mt-1.5" busy={view.doing === 'backup'} disabled={off} onClick={() => setOpen({ dialog: 'second', first: true })}>
              Set up the backup
            </AppButton>
          )}
          {mayBackUp && !maySet && (
            <AppButton kind="primary" className="mt-1.5" busy={busy || view.doing === 'backup'} disabled={off} onClick={backUp}>
              Back up now
            </AppButton>
          )}
        </div>
      ) : (
        <>
          <Boxes view={view} onChange={maySet ? () => setOpen({ dialog: 'second', first: false }) : undefined} />
          <List view={view} onRestore={maySet && isMainPc ? (backup) => setOpen({ dialog: 'restore', backup }) : undefined} off={off} />
        </>
      )}
      <div className="border-t px-4 py-2.5">
        <Hint>
          In a backup: users, clients, settings, master trades, orders and all records. Not in it: the XTS keys, the trade files of the master and the app logs.
        </Hint>
        {!isMainPc && maySet && <Hint>A backup is restored at the main PC only.</Hint>}
      </div>
      {open?.dialog === 'second' && <SecondFolderDialog view={view} isFirst={open.first} onClose={() => setOpen(null)} />}
      {open?.dialog === 'restore' && <RestoreDialog backup={open.backup} onClose={() => setOpen(null)} />}
    </>
  )
}

function Box({ name, value, children, end }: { name: string; value: ReactNode; children: ReactNode; end?: ReactNode }) {
  return (
    <div className="flex items-start justify-between gap-2.5 border-r px-4 py-3 last:border-r-0">
      <div className="min-w-0">
        <div className="text-2xs text-muted-foreground">{name}</div>
        <div className="py-px font-medium wrap-anywhere">{value}</div>
        <div className="text-2xs text-muted-foreground">{children}</div>
      </div>
      {end}
    </div>
  )
}

function Boxes({ view, onChange }: { view: Backups; onChange?: () => void }) {
  const canSave = useCanSave()
  const today = useToday()
  return (
    <div className="grid grid-cols-3 border-b">
      <Box name="When" value={`Every day at ${view.every_day_at} IST, after the report`}>
        The last {view.kept} are kept in {view.folder}
      </Box>
      <Box
        name="Second folder"
        value={view.second_folder ?? 'None'}
        end={
          onChange && (
            <AppButton size="small" disabled={!canSave} aria-label="Change the second folder" onClick={onChange}>
              {view.second_folder ? 'Change' : 'Choose'}
            </AppButton>
          )
        }
      >
        <span className={cn((view.second.state === 'away' || !view.second_folder) && 'text-warning')}>{secondWords(view, today)}</span>
      </Box>
      <Box name="Who can read it" value="No password">
        Anyone who can open the folder can read client names, codes, orders and results. Choose one that only the office can open.
      </Box>
    </div>
  )
}

function List({ view, onRestore, off }: { view: Backups; onRestore?: (backup: Backup) => void; off: boolean }) {
  const columns: Column<Backup>[] = [
    { id: 'made', head: 'Made (IST)', cell: (b) => <Num>{`${fmtDate(b.made_at)}, ${fmtTime(b.made_at)}`}</Num> },
    { id: 'why', head: 'Why', cell: (b) => reasonWords(b) },
    { id: 'size', head: 'Size', right: true, cell: (b) => <Num>{fileSize(b.bytes)}</Num> },
    {
      id: 'test',
      head: 'Test',
      cell: (b) => (
        <span className="inline-flex items-center gap-2 whitespace-nowrap">
          <StateBadge tone="ok">Good</StateBadge>
          <span className="text-2xs text-muted-foreground">{contentWords(b)}</span>
        </span>
      ),
    },
    {
      id: 'second',
      head: 'Second folder',
      cell: (b) => b.in_second_folder !== null && <StateBadge tone={b.in_second_folder ? 'ok' : 'warning'}>{b.in_second_folder ? 'Saved' : 'Not saved'}</StateBadge>,
    },
    {
      id: 'buttons',
      head: '',
      cell: (b) => (
        <div className="flex justify-end">
          <AppButton size="small" disabled={off} aria-label={`Restore the backup of ${madeWords(b)}`} onClick={() => onRestore?.(b)}>
            Restore
          </AppButton>
        </div>
      ),
    },
  ]
  return <DataTable label={`Backups, ${count(view.backups.length, 'file')}`} columns={onRestore ? columns : columns.slice(0, -1)} rows={view.backups} rowKey={(b) => b.name} minWidth={820} />
}
