// What the app does right now, what each client made today, and the newest trades of the masters.
import type { ReactNode } from 'react'
import { useInfiniteQuery, useQuery } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { markTone, StateBadge, type Tone } from '@/components/app/badges'
import { AppButton } from '@/components/app/button'
import { Banner, Refusal } from '@/components/app/note'
import { Num, Rupees, Units } from '@/components/app/numbers'
import { Loading, Nothing, PageHead, TitledPanel } from '@/components/app/page'
import { DataTable, type Column } from '@/components/app/table'
import { MarkBadge, SideTag, Two } from '@/components/run/parts'
import { RunButtons } from '@/components/run/RunButtons'
import { RUN, runNote, runSentence, seconds, stopTitle } from '@/components/run/words'
import { useToday } from '@/hooks/use-today'
import { useCanSave, useDatabase, useMe } from '@/lib/engine/live'
import { mirroring, mirroringQuery, problemsQuery, type ClientResult, type MirroringView, type StepLine } from '@/lib/engine/mirroring'
import { dashboardQuery, marketDataQuery, mastersQuery } from '@/lib/engine/queries'
import type { ActionRow } from '@/lib/engine/types'
import { whoWords } from '@/lib/engine/words'
import { capital, fmtTime } from '@/lib/format'
import { toastFailure } from '@/lib/toast'
import { GettingReady } from './GettingReady'

function Chip({ name, tone, children }: { name: string; tone: Tone; children: ReactNode }) {
  return (
    <span className="inline-flex min-h-7 items-center gap-2 rounded-md border bg-card pr-[5px] pl-2.5">
      {name}
      <StateBadge tone={tone}>{children}</StateBadge>
    </span>
  )
}

const RESULT: Column<ClientResult>[] = [
  { id: 'client', head: 'Client', cell: (c) => <Two first={<strong className="font-medium">{c.name}</strong>} second={c.account} /> },
  { id: 'size', head: 'Size', right: true, cell: (c) => <Num>{c.size}</Num> },
  { id: 'against', head: 'Against the master', cell: (c) => <Two first={<MarkBadge mark={c.against} />} second={c.master} /> },
  {
    id: 'result',
    head: 'Result',
    right: true,
    cell: (c) => <Two first={<Rupees exact={c.total} />} second={c.is_complete ? null : 'a price is missing'} />,
  },
]

const STEPS: Column<StepLine>[] = [
  { id: 'time', head: 'Time (IST)', width: '100px', cell: (s) => <Num>{fmtTime(s.traded_at)}</Num> },
  {
    id: 'trade',
    head: 'Trade',
    cell: (s) => (
      <>
        <SideTag side={s.side} /> <Units n={s.units} /> {s.contract}
      </>
    ),
  },
  {
    id: 'clients',
    head: 'Clients',
    cell: (s) => (
      <>
        <MarkBadge mark={s.summary} /> {s.not_mirrored > 0 && s.results.length > s.not_mirrored && <span className="text-muted-foreground">{s.not_mirrored} not mirrored</span>}
      </>
    ),
  },
]

const ACTIONS: Column<ActionRow>[] = [
  { id: 'time', head: 'Time', cell: (a) => <Num>{fmtTime(a.at)}</Num> },
  { id: 'who', head: 'Who', cell: whoWords },
  {
    id: 'what',
    head: 'What',
    cell: (a) => (
      <>
        {a.title} <span className="text-muted-foreground">· {a.details}</span>
      </>
    ),
  },
]

/** The worst open problem, and what the state of mirroring means for the clients. */
function Notes({ view }: { view: MirroringView }) {
  const today = useToday()
  const note = runNote(view, today)
  const may = useMe().may.includes('daily_work')
  const canSave = useCanSave()
  const allow = (client: number | null) => void mirroring.allowAgain(client).catch((e: unknown) => toastFailure('It was not allowed again', e))
  const problem = useInfiniteQuery(problemsQuery(true)).data?.pages[0]?.rows.find((p) => p.mark.light === 'bad')
  return (
    <>
      {note && (
        <Banner tone={note.tone} title={note.title}>
          {note.text}
        </Banner>
      )}
      {view.run.stops.map((stop) => (
        <Banner
          key={stop.client_id}
          tone="bad"
          title={stopTitle(stop, view.clients)}
          end={
            may && (
              <AppButton size="small" disabled={!canSave} onClick={() => allow(stop.client_id)}>
                Allow again
              </AppButton>
            )
          }
        >
          {stop.words}. Exits still go out.
        </Banner>
      ))}
      {problem && (
        <Banner
          tone="bad"
          title={problem.title}
          end={
            <AppButton size="small" kind="primary" nativeButton={false} render={<Link to="/logs" search={{ tab: 'problems' }} />}>
              See the problem
            </AppButton>
          }
        >
          {problem.details ?? problem.to_do}
        </Banner>
      )}
    </>
  )
}

function Results({ view }: { view: MirroringView }) {
  return (
    <TitledPanel title="Result today" about="All clients, open and closed, at the last prices." end={<Rupees exact={view.total} className="text-xl font-semibold" />}>
      <DataTable label="Result today" columns={RESULT} rows={view.clients} rowKey={(c) => c.id} minWidth={430} />
    </TitledPanel>
  )
}

function Trades({ view }: { view: MirroringView }) {
  return (
    <TitledPanel
      title="Latest master trades"
      about={`${view.counts.steps} today, newest first`}
      end={
        <AppButton size="small" nativeButton={false} render={<Link to="/orders" />}>
          All orders
        </AppButton>
      }
    >
      {view.steps.length > 0 ? <DataTable label="Latest master trades" columns={STEPS} rows={view.steps} rowKey={(s) => s.id} minWidth={520} /> : <Nothing>No master has traded yet today.</Nothing>}
    </TitledPanel>
  )
}

function Actions({ latest }: { latest: ActionRow[] | undefined }) {
  return (
    <TitledPanel
      title="Latest actions"
      about="Today, newest first"
      end={
        <AppButton size="small" nativeButton={false} render={<Link to="/logs" search={{ tab: 'actions' }} />}>
          All actions
        </AppButton>
      }
    >
      {!latest && <Loading />}
      {latest && (latest.length > 0 ? <DataTable label="Latest actions" columns={ACTIONS} rows={latest} rowKey={(a) => a.action_id} minWidth={420} /> : <Nothing>Nothing was done yet today.</Nothing>)}
    </TitledPanel>
  )
}

function Chips({ view }: { view: MirroringView | undefined }) {
  const disk = useQuery(dashboardQuery(useToday())).data?.free_disk
  const master = useQuery(mastersQuery).data?.light
  const prices = useQuery(marketDataQuery).data?.light
  const problems = useInfiniteQuery(problemsQuery(true)).data?.pages[0]
  const state = view && RUN[view.run.run]
  const readAfter = view?.read_after_ms ?? null
  const isRead = master?.light === 'ok' && readAfter !== null
  return (
    <div className="flex flex-wrap gap-2">
      <Chip name="Mirroring" tone={state?.tone ?? 'neutral'}>
        {state?.words ?? 'Not known'}
      </Chip>
      <Chip name="Clients" tone="neutral">
        {view?.clients.length ? `${view.clients_on} of ${view.clients.length} on` : 'None yet'}
      </Chip>
      <Chip name="Master" tone={markTone(master)}>
        {isRead ? `read ${seconds(readAfter)} after the trade` : capital(master?.words ?? 'not known')}
      </Chip>
      <Chip name="Market Data" tone={markTone(prices)}>
        {capital(prices?.words ?? 'not known')}
      </Chip>
      <Chip name="Open problems" tone={!problems ? 'neutral' : problems.open === 0 ? 'ok' : markTone({ light: problems.light, words: '' })}>
        {problems?.open || 'None'}
      </Chip>
      {disk?.low && (
        <Chip name="Free disk space" tone="bad">
          {disk.words}
        </Chip>
      )}
    </div>
  )
}

export function DashboardPage() {
  const today = useToday()
  const isUp = useDatabase()?.state === 'up'
  const { data: view, error, isPending, refetch } = useQuery(mirroringQuery)
  const old = useQuery(dashboardQuery(today)).data
  const master = useQuery(mastersQuery).data
  const prices = useQuery(marketDataQuery).data
  return (
    <>
      <PageHead title="Dashboard" about={view ? runSentence(view.run, today) : 'What the app does right now.'}>
        <RunButtons run={view?.run.run} />
      </PageHead>
      {isUp && !view && <Refusal error={error} title="The dashboard could not be read" onRetry={() => void refetch()} />}
      <Chips view={view} />
      {view && <Notes view={view} />}
      {isPending && <Loading rows={8} />}
      {view && (
        <div className="flex flex-wrap items-start gap-4">
          <div className="min-w-0 flex-[5_1_400px]">{view.clients.length > 0 ? <Results view={view} /> : <GettingReady data={old} master={master} prices={prices} />}</div>
          <div className="min-w-0 flex-[6_1_440px]">{view.clients.length > 0 ? <Trades view={view} /> : <Actions latest={old?.latest} />}</div>
        </div>
      )}
    </>
  )
}
