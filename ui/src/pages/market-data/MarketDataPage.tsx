// The Market Data page: the price connection, today's contract list, and the prices of what the master holds.
import { useState, type ReactNode } from 'react'
import { useQuery } from '@tanstack/react-query'
import { TrendingUpIcon } from 'lucide-react'
import { markTone, StateBadge } from '@/components/app/badges'
import { PlainMark } from '@/components/app/broker-key'
import { AppButton } from '@/components/app/button'
import { Banner, Refusal } from '@/components/app/note'
import { Num, Signed } from '@/components/app/numbers'
import { Loading, Nothing, PageHead, Panel, TitledPanel } from '@/components/app/page'
import { DataTable, type Column } from '@/components/app/table'
import { useSubmit } from '@/hooks/use-submit'
import { useToday } from '@/hooks/use-today'
import { engine } from '@/lib/engine/api'
import { useCanSave, useMe } from '@/lib/engine/live'
import { marketDataQuery } from '@/lib/engine/queries'
import type { FeedView, ListRow, MarketDataView, PriceRow } from '@/lib/engine/types'
import { count, fmtDay, fmtTime, fmtWhen, price } from '@/lib/format'
import { toastFailure } from '@/lib/toast'
import { cn } from '@/lib/utils'
import { FeedDialog } from './FeedDialog'
import { clockWords, noticeWords } from './words'

function Connection({ feed, may, maySet, onChange }: { feed: FeedView; may: boolean; maySet: boolean; onChange: () => void }) {
  const canSave = useCanSave()
  const today = useToday()
  const { busy, run } = useSubmit()
  const press = () =>
    void run(() =>
      (feed.is_logged_in ? engine.logOutOfMarketData() : engine.logInToMarketData()).catch((e: unknown) =>
        toastFailure(feed.is_logged_in ? 'Market Data was not logged out' : 'Market Data was not connected', e),
      ),
    )
  const facts: [string, ReactNode][] = [
    ['Logged in', feed.since ? <Num>{fmtWhen(feed.since, today)}</Num> : 'No'],
    [
      'Contracts followed',
      <>
        <Num>{feed.followed.toLocaleString('en-IN')}</Num> of {feed.allowed.toLocaleString('en-IN')} allowed by the broker
      </>,
    ],
    ['Newest price', feed.newest_at ? <Num>{fmtWhen(feed.newest_at, today)}</Num> : 'None yet'],
    ['Clock of the main PC', clockWords(feed.clock_behind_ms)],
  ]
  return (
    <Panel aria-label="Connection">
      <div className="flex flex-wrap items-center gap-2 px-4 py-3">
        <div className="min-w-0 flex-1">
          <h2 className="text-sm font-medium">Connection</h2>
          <div className="text-2xs break-all text-muted-foreground">
            {feed.server} {!feed.is_encrypted && <PlainMark />}
          </div>
        </div>
        <StateBadge tone={markTone(feed.state)}>{feed.state.words}</StateBadge>
        {may && (
          <AppButton size="small" kind={feed.is_logged_in ? 'outline' : 'primary'} busy={busy} disabled={!canSave} onClick={press}>
            {feed.is_logged_in ? 'Log out' : 'Connect again'}
          </AppButton>
        )}
        {maySet && (
          <AppButton size="small" disabled={!canSave} aria-label="Change Market Data" onClick={onChange}>
            Change
          </AppButton>
        )}
      </div>
      <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-[5px] px-4 pb-3">
        {facts.map(([name, value]) => (
          <div key={name} className="contents">
            <dt className="text-muted-foreground">{name}</dt>
            <dd>{value}</dd>
          </div>
        ))}
      </dl>
    </Panel>
  )
}

const LIST_COLUMNS: Column<ListRow>[] = [
  { id: 'segment', head: 'Segment', width: '26%', cell: (l) => l.segment },
  { id: 'contracts', head: 'Contracts', width: '20%', right: true, cell: (l) => l.contracts !== null && <Num>{l.contracts.toLocaleString('en-IN')}</Num> },
  { id: 'at', head: 'Loaded (IST)', width: '24%', cell: (l) => l.at && <Num>{fmtTime(l.at)}</Num> },
  {
    id: 'state',
    head: 'State',
    cell: (l) => (
      <>
        <StateBadge tone={markTone(l.state)}>{l.state.words}</StateBadge>
        {l.unread > 0 && <div className="text-2xs text-warning">{count(l.unread, 'line')} not read</div>}
      </>
    ),
  },
]

function ContractList({ view, may }: { view: MarketDataView; may: boolean }) {
  const canSave = useCanSave()
  const { busy, run } = useSubmit()
  const again = () => void run(() => engine.loadContracts().catch((e: unknown) => toastFailure('The contract list was not loaded', e)))
  return (
    <TitledPanel
      title={`Contract list of ${fmtDay(view.list_day)}`}
      about="Loaded once a day from 08:30 IST"
      end={
        may &&
        (view.can_load_again || busy) && (
          <AppButton size="small" busy={busy} disabled={!canSave} onClick={again}>
            Load again
          </AppButton>
        )
      }
    >
      <DataTable label="Contract list" columns={LIST_COLUMNS} rows={view.lists} rowKey={(l) => l.segment} minWidth={420} />
    </TitledPanel>
  )
}

const Rupees = ({ row, value }: { row: PriceRow; value: string | null }) =>
  value !== null && <Num className={cn(row.state.light !== 'ok' && 'text-muted-foreground')}>{price(value)}</Num>

const PRICE_COLUMNS: Column<PriceRow>[] = [
  { id: 'contract', head: 'Contract', cell: (p) => <strong className="font-medium">{p.contract}</strong> },
  { id: 'segment', head: 'Segment', cell: (p) => p.segment },
  { id: 'held', head: 'Master holds', right: true, cell: (p) => <Signed n={p.held} /> },
  { id: 'last', head: 'Last price (₹)', right: true, cell: (p) => <Rupees row={p} value={p.last} /> },
  { id: 'bid', head: 'Best buyer (₹)', right: true, cell: (p) => <Rupees row={p} value={p.bid} /> },
  { id: 'ask', head: 'Best seller (₹)', right: true, cell: (p) => <Rupees row={p} value={p.ask} /> },
  { id: 'at', head: 'Time (IST)', cell: (p) => p.at && <Num>{fmtTime(p.at)}</Num> },
  { id: 'state', head: 'State', cell: (p) => <StateBadge tone={markTone(p.state)}>{p.state.words}</StateBadge> },
]

function NotSetUp({ maySet, onSetUp }: { maySet: boolean; onSetUp: () => void }) {
  const canSave = useCanSave()
  return (
    <Panel aria-label="Market Data is not set up" className="flex flex-col items-center gap-2.5 px-5 py-12 text-center">
      <TrendingUpIcon aria-hidden="true" className="size-[34px] text-muted-foreground" />
      <h2 className="text-base font-semibold">Market Data is not set up</h2>
      <p className="max-w-[480px] text-muted-foreground">
        One Market Data key of XTS gives the live prices and the daily list of contracts with their lot sizes. Without the list no client can be given a size.
      </p>
      {maySet ? (
        <AppButton kind="primary" className="mt-1.5" disabled={!canSave} onClick={onSetUp}>
          Set up Market Data
        </AppButton>
      ) : (
        <p className="pt-1.5 text-muted-foreground">A person with the right “Everything” sets it up.</p>
      )}
    </Panel>
  )
}

export function MarketDataPage() {
  const me = useMe()
  const canSave = useCanSave()
  const today = useToday()
  const [isOpen, setIsOpen] = useState(false)
  const { data: view, error, isPending, refetch } = useQuery(marketDataQuery)
  const [maySet, may] = [me.may.includes('change_settings'), me.may.includes('daily_work')]
  const notice = view?.notice && noticeWords(view.notice, today)
  const open = () => setIsOpen(true)
  return (
    <>
      <PageHead title="Market Data" about="Live prices from XTS, and today’s list of contracts with their lot sizes." />
      {canSave && !view && <Refusal error={error} title="Market Data could not be read" onRetry={() => void refetch()} />}
      {isPending && <Loading />}
      {view && !view.feed && <NotSetUp maySet={maySet} onSetUp={open} />}
      {view?.feed && (
        <>
          {notice && (
            <Banner tone={notice.tone} title={notice.title}>
              {notice.text}
            </Banner>
          )}
          <div className="grid grid-cols-[repeat(auto-fit,minmax(420px,1fr))] gap-3">
            <Connection feed={view.feed} may={may} maySet={maySet} onChange={open} />
            <ContractList view={view} may={may} />
          </div>
          <TitledPanel title="Live prices" about="The contracts the master holds or traded today.">
            {view.prices.length > 0 ? (
              <DataTable label="Live prices" columns={PRICE_COLUMNS} rows={view.prices} rowKey={(p) => `${p.segment} ${p.contract}`} minWidth={940} />
            ) : (
              <Nothing>The master holds nothing and has not traded today.</Nothing>
            )}
          </TitledPanel>
        </>
      )}
      {view && isOpen && <FeedDialog feed={view.feed} onClose={() => setIsOpen(false)} />}
    </>
  )
}
