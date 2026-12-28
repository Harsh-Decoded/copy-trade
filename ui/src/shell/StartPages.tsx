// While the app starts or stops, and when a check of the start failed.
import { CircleCheckIcon, CircleMinusIcon, CircleXIcon, FolderIcon, RotateCwIcon } from 'lucide-react'
import { ModeBadge } from '@/components/app/badges'
import { BrandMark } from '@/components/app/brand'
import { AppButton } from '@/components/app/button'
import { Spinner } from '@/components/ui/spinner'
import { brand } from '@/lib/brand'
import { engine } from '@/lib/engine/api'
import type { Check, CheckName, StartupReport } from '@/lib/engine/types'
import { toastFailure } from '@/lib/toast'
import { cn } from '@/lib/utils'

export function BusyPage({ words }: { words: string }) {
  return (
    <main className="flex h-full flex-col items-center justify-center gap-4 bg-sidebar">
      <BrandMark className="size-10" />
      <p role="status" className="flex items-center gap-2 text-muted-foreground">
        <Spinner /> {words}
      </p>
    </main>
  )
}

const CHECKS: Record<CheckName, string> = {
  one_copy: 'Only one copy',
  settings: 'Settings',
  log_folder: 'Log folder',
  database: 'Database',
  users: 'Users',
}

const STATE = {
  passed: { Icon: CircleCheckIcon, words: 'Passed', colour: 'text-success' },
  failed: { Icon: CircleXIcon, words: 'Failed', colour: 'text-destructive' },
  not_checked: { Icon: CircleMinusIcon, words: 'Not checked', colour: 'text-muted-foreground' },
}

function CheckRow({ check }: { check: Check }) {
  const { Icon, words, colour } = STATE[check.state]
  const failed = check.state === 'failed'
  return (
    <li
      className={cn(
        'grid grid-cols-[18px_120px_minmax(0,1fr)] gap-2.5 border-t px-3 py-[9px] first:border-t-0',
        failed && 'bg-destructive/12',
      )}
    >
      <Icon role="img" aria-label={words} className={cn('mt-0.5 size-4', colour)} />
      <span className="font-medium">{CHECKS[check.name]}</span>
      <span className={cn('wrap-anywhere', failed ? 'text-destructive' : 'text-muted-foreground')}>{check.detail}</span>
    </li>
  )
}

export function StartCheckPage({ report }: { report: StartupReport }) {
  const openLogs = () => void engine.openLogFolder().catch((e: unknown) => toastFailure('The log folder did not open', e))
  return (
    <div className="flex h-full items-center justify-center overflow-y-auto bg-sidebar p-6">
      <main className="flex w-[620px] max-w-full flex-col gap-4 rounded-xl border bg-card p-5">
        <div className="flex items-center gap-2.5">
          <BrandMark />
          <strong className="text-sm font-medium">{brand.product}</strong>
          <span className="ml-auto">
            <ModeBadge />
          </span>
        </div>
        <div>
          <h1 className="text-[1.1875rem] leading-[25px] font-semibold">{brand.product} could not start</h1>
          <p className="mt-0.5 text-muted-foreground">One check failed. Nothing is mirrored until every check passes.</p>
        </div>
        <ul className="overflow-hidden rounded-lg border">
          {report.checks.map((check) => (
            <CheckRow key={check.name} check={check} />
          ))}
        </ul>
        <p className="text-muted-foreground">
          Number for support: <span className="font-mono text-[0.78125rem]">{report.support_number}</span>
        </p>
        <div className="flex flex-wrap gap-2">
          <AppButton kind="primary" autoFocus onClick={() => void engine.retryStartup()}>
            <RotateCwIcon />
            Retry
          </AppButton>
          <AppButton disabled={!report.has_log_folder} onClick={openLogs}>
            <FolderIcon />
            Open log folder
          </AppButton>
          <AppButton kind="quiet" className="ml-auto" onClick={() => void engine.quit()}>
            Quit
          </AppButton>
        </div>
      </main>
    </div>
  )
}
