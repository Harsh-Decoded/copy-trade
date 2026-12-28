// The question before mirroring starts: everything that was looked at, with the way to what must be solved first.
import { useQuery } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { CircleCheckIcon, CircleMinusIcon, CircleXIcon, PlayIcon, TriangleAlertIcon } from 'lucide-react'
import { AppButton } from '@/components/app/button'
import { AppDialog } from '@/components/app/dialog'
import { Banner, Refusal } from '@/components/app/note'
import { Loading } from '@/components/app/page'
import { useSubmit } from '@/hooks/use-submit'
import { useCanSave } from '@/lib/engine/live'
import { mirroring, startCheckQuery, type CheckAbout, type StartCheck } from '@/lib/engine/mirroring'
import type { Mark } from '@/lib/engine/types'
import { count } from '@/lib/format'
import { MODE } from './words'

const ICON = {
  ok: { Icon: CircleCheckIcon, colour: 'text-success', words: 'Good' },
  warn: { Icon: TriangleAlertIcon, colour: 'text-warning', words: 'Warning' },
  bad: { Icon: CircleXIcon, colour: 'text-destructive', words: 'Not possible yet' },
  none: { Icon: CircleMinusIcon, colour: 'text-muted-foreground', words: 'Not known' },
} satisfies Record<Mark['light'], unknown>

/** Where a person solves it. */
const PAGE: Partial<Record<CheckAbout, { to: '/master' | '/accounts' | '/market-data'; name: string }>> = {
  files: { to: '/master', name: 'Master source' },
  master: { to: '/accounts', name: 'Accounts' },
  contracts: { to: '/market-data', name: 'Market Data' },
  prices: { to: '/market-data', name: 'Market Data' },
  clients: { to: '/accounts', name: 'Accounts' },
}

function Checks({ checks, onLeave }: { checks: StartCheck['checks']; onLeave: () => void }) {
  return (
    <ul aria-label="What was looked at">
      {checks.map(({ about, title, mark }) => {
        const { Icon, colour, words } = ICON[mark.light]
        const page = mark.light === 'ok' ? undefined : PAGE[about]
        return (
          <li key={about} className="flex items-center gap-2.5 border-t py-1.5">
            <Icon role="img" aria-label={words} className={`size-[17px] shrink-0 ${colour}`} />
            <div className="min-w-0 flex-1">
              <strong className="font-medium">{title}</strong>
              <div className="text-2xs leading-4 text-muted-foreground">{mark.words}</div>
            </div>
            {page && (
              <AppButton size="small" nativeButton={false} render={<Link to={page.to} />} onClick={onLeave}>
                Open {page.name}
              </AppButton>
            )}
          </li>
        )
      })}
    </ul>
  )
}

function words(check: StartCheck | undefined): { title: string; about: string } {
  if (!check) return { title: 'Start mirroring?', about: 'The app looks at everything first.' }
  if (check.can_start) {
    const about = check.mode === 'test' ? 'Pretend orders only. Nothing goes to the broker.' : 'Real orders go to the broker.'
    return { title: `Start mirroring in ${MODE[check.mode]}?`, about }
  }
  const red = check.checks.filter((c) => c.mark.light === 'bad').length
  return { title: 'Mirroring cannot start yet', about: `${count(red, 'thing')} in red ${red === 1 ? 'has' : 'have'} to be solved first. Yellow ones do not stop it.` }
}

export function StartDialog({ onClose }: { onClose: () => void }) {
  const { data: check, error, isFetching, refetch } = useQuery(startCheckQuery)
  const { busy, refusal, run } = useSubmit()
  const canSave = useCanSave()
  const { title, about } = words(check)
  const canStart = check?.can_start ?? false
  const start = async () => {
    if (await run(mirroring.start)) onClose()
    // What stopped it shows in the list.
    else void refetch()
  }
  return (
    <AppDialog
      title={title}
      about={about}
      width={640}
      busy={busy}
      onClose={onClose}
      onSubmit={() => canStart && canSave && void start()}
      buttons={
        <>
          <AppButton kind="quiet" disabled={busy} onClick={onClose}>
            Cancel
          </AppButton>
          <AppButton kind={check && !canStart ? 'primary' : 'outline'} busy={isFetching} disabled={busy} onClick={() => void refetch()}>
            Check again
          </AppButton>
          <AppButton type="submit" kind={canStart ? 'primary' : 'outline'} busy={busy} disabled={!canStart || !canSave}>
            <PlayIcon />
            {check ? `Start in ${MODE[check.mode]}` : 'Start'}
          </AppButton>
        </>
      }
    >
      {!check && !error && <Loading rows={7} />}
      <Refusal error={error} title="It could not be looked at" />
      {check && <Checks checks={check.checks} onLeave={onClose} />}
      {canStart && check!.held_by_masters > 0 && (
        <Banner tone="warning" title={`The masters already hold ${count(check!.held_by_masters, 'position')}`}>
          No client gets them now. A client joins a contract when its master has closed it and opens it again.
        </Banner>
      )}
      <Refusal error={refusal} title="Mirroring was not started" />
    </AppDialog>
  )
}
