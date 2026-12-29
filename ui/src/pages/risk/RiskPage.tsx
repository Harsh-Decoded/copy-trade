// The Risk page: the largest loss and profit of each client for the day, how near the result of today is, and what the
// app does at a limit.
import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { StateBadge } from '@/components/app/badges'
import { AppButton } from '@/components/app/button'
import { Banner, Refusal } from '@/components/app/note'
import { Num, Rupees } from '@/components/app/numbers'
import { Loading, Nothing, PageHead, Panel, TitledPanel } from '@/components/app/page'
import { DataTable, type Column } from '@/components/app/table'
import { Switch } from '@/components/ui/switch'
import { useCanSave, useMe } from '@/lib/engine/live'
import { riskCalls, riskQuery, type ClientRisk, type LimitSide } from '@/lib/engine/risk'
import { fmtClock } from '@/lib/format'
import { toastFailure } from '@/lib/toast'
import { AllowAgainDialog, type Stopped } from './AllowAgainDialog'
import { AtLimitPanel } from './AtLimitPanel'
import { LimitsDialog } from './LimitsDialog'
import { Meter } from './Meter'
import { aboutPage, draftOf, limitWords, passedNow, stateWords, todayWords } from './words'

type Open = { dialog: 'limits'; client: ClientRisk; switchesOn?: boolean } | { dialog: 'allow'; client: ClientRisk; stop: Stopped }

function NotWatched({ client, since, isLive }: { client: ClientRisk; since: string; isLive: boolean }) {
  return (
    <Banner
      tone="bad"
      title={`The limits of ${client.name} cannot be watched since ${fmtClock(since)}`}
      end={
        <AppButton size="small" nativeButton={false} render={<Link to={isLive ? '/accounts' : '/market-data'} />}>
          {isLive ? 'Open Accounts' : 'Open Market Data'}
        </AppButton>
      }
    >
      The result of today is not known. New trades go on, and no limit stops or closes anything. {isLive ? 'Log in again' : 'Bring the prices back'} or
      switch the client off.
    </Banner>
  )
}

function Limit({ client, side }: { client: ClientRisk; side: LimitSide }) {
  const [normal, now] = side === 'loss' ? [client.loss, client.loss_now] : [client.profit, client.profit_now]
  const shown = now ?? normal
  const today = todayWords(normal, now, client.is_on)
  if (shown === null) return <span className="text-muted-foreground">not set</span>
  return (
    <div>
      <Num>{limitWords(side, shown)}</Num>
      {today && <div className="text-2xs leading-4 whitespace-nowrap text-muted-foreground">{today}</div>}
    </div>
  )
}

function State({ client }: { client: ClientRisk }) {
  const { tone, words, more } = stateWords(client)
  return (
    <div>
      <StateBadge tone={tone}>{words}</StateBadge>
      {more && <div className="text-2xs leading-4 text-muted-foreground">{more}</div>}
    </div>
  )
}

function Limits({ clients, maySet, onOpen }: { clients: ClientRisk[]; maySet: boolean; onOpen: (open: Open) => void }) {
  const canSave = useCanSave()
  const flip = (client: ClientRisk, is_on: boolean) => {
    // Without an amount there is nothing to watch, so the switch asks for one first. A limit that is passed already stops
    // the client at once, and can close its positions, so the form says that before.
    const asksFirst = (client.loss === null && client.profit === null) || passedNow({ ...draftOf(client), is_on }, client) !== null
    if (is_on && asksFirst) return onOpen({ dialog: 'limits', client, switchesOn: true })
    void riskCalls
      .saveLimits({ ...draftOf(client), is_on })
      .catch((e: unknown) => toastFailure(`The limits of ${client.name} were not switched ${is_on ? 'on' : 'off'}`, e))
  }
  const columns: Column<ClientRisk>[] = [
    {
      id: 'client',
      head: 'Client',
      width: '13%',
      cell: (c) => (
        <div>
          <strong className="font-medium">{c.name}</strong>
          <div className="text-2xs leading-4 text-muted-foreground">{c.account}</div>
        </div>
      ),
    },
    {
      id: 'limits',
      head: 'Limits',
      cell: (c) => (
        <span className="inline-flex items-center gap-2">
          <Switch checked={c.is_on} disabled={!maySet || !canSave} onCheckedChange={(on) => flip(c, on)} aria-label={`Limits for ${c.name}`} />
          {c.is_on ? 'On' : 'Off'}
        </span>
      ),
    },
    { id: 'loss', head: 'Loss limit', right: true, cell: (c) => <Limit client={c} side="loss" /> },
    { id: 'meter', head: 'Loss | profit so far', width: '19%', cell: (c) => <Meter client={c} /> },
    { id: 'profit', head: 'Profit limit', right: true, cell: (c) => <Limit client={c} side="profit" /> },
    { id: 'result', head: 'Result now', right: true, cell: (c) => <Rupees exact={c.result} /> },
    { id: 'state', head: 'State', width: '16%', cell: (c) => <State client={c} /> },
    {
      id: 'buttons',
      head: '',
      cell: (c) => {
        const { state } = c
        return (
          <div className="flex justify-end gap-1.5">
            {state.is === 'only_closing' && (
              <AppButton size="small" kind="primary" disabled={!canSave} aria-label={`Allow ${c.name} again`} onClick={() => onOpen({ dialog: 'allow', client: c, stop: state })}>
                Allow again
              </AppButton>
            )}
            <AppButton size="small" disabled={!canSave} aria-label={`Change the limits of ${c.name}`} onClick={() => onOpen({ dialog: 'limits', client: c })}>
              Change
            </AppButton>
          </div>
        )
      },
    },
  ]
  return (
    <TitledPanel title="Limits for today" about="The solid line is zero. The dashed line is the warning at 80% of the loss limit.">
      {clients.length > 0 ? (
        <DataTable label="Limits for today" columns={maySet ? columns : columns.slice(0, -1)} rows={clients} rowKey={(c) => c.id} minWidth={1000} />
      ) : (
        <Nothing>No client yet. Clients are added in Accounts.</Nothing>
      )}
    </TitledPanel>
  )
}

function WhatCounts({ isLive }: { isLive: boolean }) {
  return (
    <TitledPanel title="What counts" about="For the loss limit and the profit limit.">
      <ul className="flex list-disc flex-col gap-[5px] pr-4 pb-4 pl-[34px] text-muted-foreground">
        <li>
          {isLive
            ? 'The whole account today, the client’s own trades included, before brokerage and taxes.'
            : 'In TEST only the pretend trades of the app. In LIVE the whole account, the client’s own trades included.'}
        </li>
        <li>A stop lasts for the day, also when the result gets better. The next trading day starts new.</li>
        <li>Largest position and largest order are set in Accounts.</li>
      </ul>
    </TitledPanel>
  )
}

export function RiskPage() {
  const me = useMe()
  const { data: view, error, isPending, refetch } = useQuery(riskQuery)
  const [open, setOpen] = useState<Open | null>(null)
  const maySet = me.may.includes('change_settings')
  const isLive = view?.mode === 'live'
  const close = () => setOpen(null)
  return (
    <>
      <PageHead title="Risk" about={aboutPage(view?.mode ?? 'test')} />
      {view?.clients.map((c) => c.state.is === 'not_watched' && <NotWatched key={c.id} client={c} since={c.state.since} isLive={isLive} />)}
      {error && !view && <Refusal error={error} title="The limits could not be read" onRetry={() => void refetch()} />}
      {isPending && (
        <Panel aria-label="Limits for today">
          <Loading />
        </Panel>
      )}
      {view && (
        <>
          <Limits clients={view.clients} maySet={maySet} onOpen={setOpen} />
          <div className="grid shrink-0 grid-cols-[repeat(auto-fit,minmax(420px,1fr))] gap-3">
            <AtLimitPanel atLimit={view.at_limit} isLive={isLive} maySet={maySet} />
            <WhatCounts isLive={isLive} />
          </div>
        </>
      )}
      {open?.dialog === 'limits' && <LimitsDialog client={open.client} switchesOn={open.switchesOn} closes={view?.at_limit.closes ?? false} onClose={close} />}
      {open?.dialog === 'allow' && <AllowAgainDialog client={open.client} stop={open.stop} onClose={close} />}
    </>
  )
}
