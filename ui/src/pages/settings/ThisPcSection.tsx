// Settings, This PC and version: the start with Windows, what is installed and where it keeps its things.
import { useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { DownloadIcon, FolderIcon } from 'lucide-react'
import { AppButton } from '@/components/app/button'
import { AppDialog } from '@/components/app/dialog'
import { Refusal } from '@/components/app/note'
import { Num } from '@/components/app/numbers'
import { Loading } from '@/components/app/page'
import { Switch } from '@/components/ui/switch'
import { useSubmit } from '@/hooks/use-submit'
import { brand } from '@/lib/brand'
import { engine } from '@/lib/engine/api'
import { daily, thisPcQuery, type ThisPc, type VersionChanges } from '@/lib/engine/daily'
import { useCanSave, useMe, useOffice } from '@/lib/engine/live'
import type { OfficePc } from '@/lib/engine/office'
import { count, fmtDate, fmtTime } from '@/lib/format'
import { fileSize } from '@/lib/size'
import { toastFailure } from '@/lib/toast'
import { cn } from '@/lib/utils'
import { Facts, Hint, SettingsPart, type Fact } from './parts'
import { ProblemFileDialog } from './ProblemFileDialog'
import { versionTitle } from './words'

export function ThisPcSection() {
  const pc = useQuery(thisPcQuery)
  const office = useOffice()
  if (!pc.data) return pc.error ? <div className="p-4"><Refusal error={pc.error} title="The version could not be read" onRetry={() => void pc.refetch()} /></div> : <Loading />
  return (
    <>
      {office ? <AnOfficePc office={office} /> : <StartWithWindows pc={pc.data} />}
      <VersionPart pc={pc.data} />
      <Support />
    </>
  )
}

function AnOfficePc({ office }: { office: OfficePc }) {
  return (
    <SettingsPart title={office.pc} about="This is an office PC.">
      <Facts items={[{ name: 'Main PC', value: office.main_pc }]} />
      <Hint>
        {brand.product} runs on the main PC and mirrors there. This PC shows it over an encrypted connection and keeps nothing of it but its own app log. To
        connect it to another address, or to use it without the main PC: log out and press “Change the connection” on the log in page.
      </Hint>
    </SettingsPart>
  )
}

function StartWithWindows({ pc }: { pc: ThisPc }) {
  const queries = useQueryClient()
  const maySet = useMe().may.includes('change_settings')
  const canSave = useCanSave()
  const { busy, run } = useSubmit()
  const flip = (on: boolean) =>
    void run(async () => {
      await daily.startWithWindows(on).catch((e: unknown) => toastFailure('The start with Windows was not changed', e))
      await queries.invalidateQueries({ queryKey: thisPcQuery.queryKey })
    })
  const on = pc.starts_with_windows
  return (
    <SettingsPart title="Start with Windows" about={`For this PC and the Windows user ${pc.windows_user}.`}>
      <label className="flex min-h-7 items-center gap-2">
        <Switch checked={on === true} disabled={!maySet || !canSave || busy || on === null} onCheckedChange={flip} aria-label="Start with Windows" />
        {on ? 'On' : 'Off'}
      </label>
      <Hint>
        {on === null
          ? 'Only an installed copy can start with Windows; this one runs from the source code.'
          : `${brand.product} opens at its log in page once somebody has signed in to Windows. It does not start mirroring.`}
      </Hint>
    </SettingsPart>
  )
}

function VersionPart({ pc }: { pc: ThisPc }) {
  const [shown, setShown] = useState(false)
  const maySet = useMe().may.includes('change_settings')
  const { about, database, free_disk } = pc
  const size = database ? `, ${count(database.tables, 'table')}, ${fileSize(database.bytes)}` : ''
  const facts: Fact[] = [
    { name: 'Made on', value: <Num>{`${fmtDate(about.built_at)}, ${fmtTime(about.built_at)} IST, code ${about.commit}`}</Num> },
    { name: 'Database', value: `${about.database}${size}` },
    { name: 'Data folder', value: about.data_folder },
    { name: 'Log folder', value: about.log_folder },
    { name: 'Free disk space', value: <span className={cn(free_disk.low && 'text-destructive')}>{free_disk.words ?? 'cannot be read'}</span> },
  ]
  const openLogs = () => void engine.openLogFolder().catch((e: unknown) => toastFailure('The log folder did not open', e))
  return (
    <SettingsPart title={`Version ${about.version}`} about="What runs here, and where it keeps its things.">
      <Facts items={facts} />
      <div className="flex flex-wrap gap-2">
        <AppButton size="small" onClick={() => setShown(true)}>
          What changed in each version
        </AppButton>
        <AppButton size="small" onClick={openLogs}>
          <FolderIcon />
          Open log folder
        </AppButton>
        {maySet && (
          <AppButton size="small" nativeButton={false} render={<Link to="/guide" />}>
            Open the set-up guide
          </AppButton>
        )}
      </div>
      {shown && <ChangesDialog changes={pc.changes} onClose={() => setShown(false)} />}
    </SettingsPart>
  )
}

function ChangesDialog({ changes, onClose }: { changes: VersionChanges[]; onClose: () => void }) {
  return (
    <AppDialog
      title="What changed in each version"
      about="The newest comes first."
      width={700}
      onClose={onClose}
      buttons={
        <AppButton kind="primary" autoFocus onClick={onClose}>
          Close
        </AppButton>
      }
    >
      {changes.map((one) => (
        <section key={one.version ?? 'next'} className="grid gap-1.5">
          <h3 className="font-semibold">{versionTitle(one)}</h3>
          {one.groups.map((group) => (
            <div key={group.title}>
              <h4 className="text-muted-foreground">{group.title}</h4>
              <ul className="list-disc pl-5">
                {group.points.map((point) => (
                  <li key={point}>{point}</li>
                ))}
              </ul>
            </div>
          ))}
        </section>
      ))}
    </AppDialog>
  )
}

function Support() {
  const [isOpen, setOpen] = useState(false)
  const may = useMe().may.includes('daily_work')
  return (
    <SettingsPart title="Support" about="When something went wrong and you want help.">
      <div>
        <AppButton size="small" disabled={!may} onClick={() => setOpen(true)}>
          <DownloadIcon />
          Save problem file
        </AppButton>
      </div>
      <Hint>
        One file with the logs and the state of the app. No key, no password, no client name or code is in it. The app sends it nowhere: you do.
      </Hint>
      {isOpen && <ProblemFileDialog onClose={() => setOpen(false)} />}
    </SettingsPart>
  )
}
