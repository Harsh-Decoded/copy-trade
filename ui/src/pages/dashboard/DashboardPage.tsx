// What the app does right now, what is still needed before it can mirror, and what was done today.
import type { ReactNode } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { CircleCheckIcon, CircleMinusIcon } from 'lucide-react'
import { markTone, StateBadge, type Tone } from '@/components/app/badges'
import { AppButton } from '@/components/app/button'
import { Refusal } from '@/components/app/note'
import { Loading, Nothing, PageHead, TitledPanel } from '@/components/app/page'
import { DataTable, type Column } from '@/components/app/table'
import { useToday } from '@/hooks/use-today'
import { useDatabase, useMe } from '@/lib/engine/live'
import { accountsQuery, dashboardQuery, marketDataQuery, mastersQuery } from '@/lib/engine/queries'
import type { ActionRow, Dashboard } from '@/lib/engine/types'
import { whoWords } from '@/lib/engine/words'
import { capital, count, fmtTime } from '@/lib/format'

function Chip({ name, tone, children }: { name: string; tone: Tone; children: ReactNode }) {
  return (
    <span className="inline-flex min-h-7 items-center gap-2 rounded-md border bg-card pr-[5px] pl-2.5">
      {name}
      <StateBadge tone={tone}>{children}</StateBadge>
    </span>
  )
}

function Step({ done, title, about, end }: { done: boolean; title: string; about: string; end?: ReactNode }) {
  const Icon = done ? CircleCheckIcon : CircleMinusIcon
  return (
    <li className="flex items-center gap-3 border-t px-4 py-2.5">
      <Icon role="img" aria-label={done ? 'Done' : 'Open'} className={`size-[18px] shrink-0 ${done ? 'text-success' : 'text-muted-foreground'}`} />
      <div className="min-w-0 flex-1">
        <strong className="font-medium">{title}</strong>
        <div className="text-2xs text-muted-foreground">{about}</div>
      </div>
      {end}
    </li>
  )
}

const usersWords = ({ users, admins }: Dashboard): string =>
  `${count(users, 'user')}, ${admins} of them ${admins === 1 ? 'admin' : 'admins'}`

const COLUMNS: Column<ActionRow>[] = [
  { id: 'time', head: 'Time', cell: (a) => <span className="font-mono text-[0.78125rem] whitespace-nowrap">{fmtTime(a.at)}</span> },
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

export function DashboardPage() {
  const me = useMe()
  const database = useDatabase()
  const { data, error, isPending, refetch } = useQuery(dashboardQuery(useToday()))
  const master = useQuery(mastersQuery).data
  const clients = useQuery(accountsQuery).data?.clients
  const prices = useQuery(marketDataQuery).data
  const on = clients?.filter((c) => c.is_on).length ?? 0
  const up = database?.state === 'up'
  const disk = data?.free_disk
  return (
    <>
      <PageHead title="Dashboard" about="Mirroring is stopped. Nothing is sent to any client." />
      {up && <Refusal error={error} title="The dashboard could not be read" onRetry={() => void refetch()} />}
      <div className="flex flex-wrap gap-2">
        <Chip name="Mirroring" tone="neutral">
          Stopped
        </Chip>
        <Chip name="Database" tone={up ? 'ok' : 'bad'}>
          {up ? 'Up' : 'Stopped'}
        </Chip>
        <Chip name="Master" tone={markTone(master?.light)}>
          {capital(master?.light.words ?? 'not known')}
        </Chip>
        <Chip name="Clients" tone="neutral">
          {clients?.length ? `${on} of ${clients.length} on` : 'None yet'}
        </Chip>
        <Chip name="Market Data" tone={markTone(prices?.light)}>
          {capital(prices?.light.words ?? 'not known')}
        </Chip>
        <Chip name="Free disk space" tone={disk?.words ? (disk.low ? 'bad' : 'ok') : 'neutral'}>
          {disk?.words ?? 'Not known'}
        </Chip>
      </div>
      <div className="flex flex-wrap items-start gap-4">
        <div className="min-w-0 flex-[1_1_380px]">
          <TitledPanel title="Getting ready" about="What is needed before mirroring can start">
            <ol>
              <Step
                done
                title="Users"
                about={data ? usersWords(data) : 'Who can log in'}
                end={
                  me.may.includes('manage_users') && (
                    <AppButton size="small" nativeButton={false} render={<Link to="/users" />}>
                      Open Users
                    </AppButton>
                  )
                }
              />
              <Step
                done={!!master?.title}
                title="Master source"
                about={master?.title ?? 'XTS and GETS trade files'}
                end={
                  <AppButton size="small" nativeButton={false} render={<Link to="/master" />}>
                    Open Master source
                  </AppButton>
                }
              />
              <Step
                done={!!clients?.length}
                title="Accounts"
                about={clients?.length ? `${count(clients.length, 'client')}, ${on} of them on` : 'The clients, their size and the XTS log ins'}
                end={
                  <AppButton size="small" nativeButton={false} render={<Link to="/accounts" />}>
                    Open Accounts
                  </AppButton>
                }
              />
              <Step
                done={!!prices?.feed}
                title="Market Data"
                about={prices?.feed ? `Log in ${prices.feed.user_id}` : 'Live prices and the daily contract list'}
                end={
                  <AppButton size="small" nativeButton={false} render={<Link to="/market-data" />}>
                    Open Market Data
                  </AppButton>
                }
              />
              <Step done={false} title="Start in TEST" about="Mirrors with pretend orders. Not built yet" />
            </ol>
          </TitledPanel>
        </div>
        <div className="min-w-0 flex-[1.15_1_420px]">
          <TitledPanel
            title="Latest actions"
            about="Today, newest first"
            end={
              <AppButton size="small" nativeButton={false} render={<Link to="/logs" />}>
                All actions
              </AppButton>
            }
          >
            {data ? (
              data.latest.length > 0 ? (
                <DataTable label="Latest actions" columns={COLUMNS} rows={data.latest} rowKey={(a) => a.action_id} minWidth={420} />
              ) : (
                <Nothing>Nothing was done yet today.</Nothing>
              )
            ) : (
              isPending && <Loading />
            )}
          </TitledPanel>
        </div>
      </div>
    </>
  )
}
