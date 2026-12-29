// What was read: the master's positions, today's trades, and the lines that could not be read.
import { useState, type ReactNode } from 'react'
import { useQuery, type UseQueryResult } from '@tanstack/react-query'
import { StateBadge } from '@/components/app/badges'
import { AppButton } from '@/components/app/button'
import { Refusal } from '@/components/app/note'
import { Loading, Nothing, Panel } from '@/components/app/page'
import { DataTable, SearchBox, type Column } from '@/components/app/table'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { useToday } from '@/hooks/use-today'
import { engine } from '@/lib/engine/api'
import { useCanSave } from '@/lib/engine/live'
import { masterLinesQuery, masterPositionsQuery, masterTradesQuery } from '@/lib/engine/queries'
import type { MasterLine, MasterPosition, MasterTrade, MasterView } from '@/lib/engine/types'
import { count, fmtDayTime, fmtTime, istDay, price } from '@/lib/format'
import { toastFailure } from '@/lib/toast'
import { cn } from '@/lib/utils'
import { Num, Signed, Units } from '@/components/app/numbers'
import { useChosenMaster } from './chosen'
import { LineDialog } from './LineDialog'
import { afterWords, fromWords, matching, seenWords } from './words'

const POSITIONS: Column<MasterPosition>[] = [
  { id: 'contract', head: 'Contract', cell: (p) => <strong className="font-medium">{p.contract}</strong> },
  { id: 'segment', head: 'Segment', cell: (p) => p.segment },
  { id: 'product', head: 'Product', cell: (p) => p.product.toUpperCase() },
  { id: 'from', head: 'From', cell: (p) => <span className="text-muted-foreground">{fromWords(p.from)}</span> },
  { id: 'earlier', head: 'From earlier days', right: true, cell: (p) => <Signed n={p.earlier_days} /> },
  { id: 'bought', head: 'Bought today', right: true, cell: (p) => <Units n={p.bought_today} /> },
  { id: 'sold', head: 'Sold today', right: true, cell: (p) => <Units n={p.sold_today} /> },
  { id: 'now', head: 'Holds now', right: true, cell: (p) => <Signed n={p.now} className="font-semibold" /> },
]
/** The time alone for a trade of today, the day too for an older one. */
const lastTrade = (today: string): Column<MasterPosition> => ({
  id: 'last',
  head: 'Last trade (IST)',
  cell: ({ last_trade_at: at }) => at && <Num>{istDay(at) === today ? fmtTime(at) : fmtDayTime(at)}</Num>,
})

const TRADES: Column<MasterTrade>[] = [
  { id: 'at', head: 'Time (IST)', cell: (t) => <Num>{fmtTime(t.at)}</Num> },
  { id: 'from', head: 'From', cell: (t) => fromWords(t.from) },
  { id: 'contract', head: 'Contract', cell: (t) => <strong className="font-medium">{t.contract}</strong> },
  { id: 'side', head: 'Side', cell: (t) => <span className={t.is_buy ? 'text-success' : 'text-destructive'}>{t.is_buy ? 'Buy' : 'Sell'}</span> },
  { id: 'units', head: 'Quantity', right: true, cell: (t) => <Units n={t.units} /> },
  { id: 'price', head: 'Price (₹)', right: true, cell: (t) => <Num>{price(t.price)}</Num> },
  { id: 'order', head: 'Order number', cell: (t) => t.order && <Num>{t.order}</Num> },
  { id: 'after', head: 'Read after', right: true, cell: (t) => <Num>{afterWords(t.read_after_tenths)}</Num> },
]

/** An account has one source, so nobody asks which file a trade came from. */
const of = <Row,>(columns: Column<Row>[], isAccount: boolean) => (isAccount ? columns.filter((column) => column.id !== 'from') : columns)

/** A busy master has thousands of trades a day; more rows than a person reads would only slow the page down. */
const ROWS_AT_ONCE = 200

function Rows<Row>({
  query,
  search,
  words,
  what,
  none,
  children,
}: {
  query: UseQueryResult<Row[]>
  search: string
  words: (row: Row) => string
  /** Such as "contract", for "No contract fits". */
  what: string
  none: string
  children: (rows: Row[]) => ReactNode
}) {
  const [most, setMost] = useState(ROWS_AT_ONCE)
  const canRead = useCanSave()
  const { data, error, isPending, refetch } = query
  if (error && canRead) {
    return (
      <div className="p-4">
        <Refusal error={error} title="This could not be shown" onRetry={() => void refetch()} />
      </div>
    )
  }
  if (isPending || !data) return <Loading rows={6} />
  const found = matching(data, search, words)
  if (found.length === 0) return <Nothing>{search ? `No ${what} fits “${search}”.` : none}</Nothing>
  return (
    <>
      {children(found.slice(0, most))}
      {found.length > most && (
        <div className="flex items-center justify-between gap-2 border-t px-4 py-2 text-2xs text-muted-foreground">
          {most.toLocaleString('en-IN')} of {found.length.toLocaleString('en-IN')} shown
          <AppButton size="small" onClick={() => setMost(most + ROWS_AT_ONCE)}>
            Show more
          </AppButton>
        </div>
      )}
    </>
  )
}

const NOT_YET = 'No trade of the master was read yet.'

function PositionsTab({ search, isAccount }: { search: string; isAccount: boolean }) {
  const today = useToday()
  return (
    <Rows query={useQuery(masterPositionsQuery(useChosenMaster()))} search={search} words={(p) => `${p.contract} ${p.segment}`} what="contract" none={NOT_YET}>
      {(rows) => <DataTable label="Positions of the master" columns={[...of(POSITIONS, isAccount), lastTrade(today)]} rows={rows} rowKey={(p) => `${p.segment} ${p.contract} ${p.product}`} minWidth={900} />}
    </Rows>
  )
}

function TradesTab({ search, isAccount }: { search: string; isAccount: boolean }) {
  return (
    <Rows
      query={useQuery(masterTradesQuery(useChosenMaster()))}
      search={search}
      words={(t) => `${t.contract} ${t.order ?? ''} ${t.is_buy ? 'buy' : 'sell'}`}
      what="trade"
      none="No trade of the master was read yet today."
    >
      {(rows) => (
        <DataTable
          label="Trades of the master today"
          columns={of(TRADES, isAccount)}
          // Trades have no number of their own here; two alike in every column are still two trades.
          rows={rows.map((trade, place) => ({ ...trade, key: rows.length - place }))}
          rowKey={(t) => t.key}
          minWidth={900}
        />
      )}
    </Rows>
  )
}

const lineColumns = (chosen: number, today: string, may: boolean, canSave: boolean, onShow: (line: MasterLine) => void): Column<MasterLine>[] => [
  { id: 'at', head: 'Read at (IST)', width: '13%', cell: (l) => <Num>{istDay(l.read_at) === today ? fmtTime(l.read_at) : fmtDayTime(l.read_at)}</Num> },
  { id: 'file', head: 'File', width: '12%', cell: (l) => l.file },
  { id: 'line', head: 'Line', width: '7%', right: true, cell: (l) => l.line !== null && <Units n={l.line} /> },
  {
    id: 'reason',
    head: 'Why it was not read',
    cell: (l) => (
      <>
        {l.reason}
        {l.more > 0 && <span className="text-muted-foreground"> · and {count(l.more, 'more line')} like it</span>}
      </>
    ),
  },
  {
    id: 'state',
    head: 'State',
    width: '21%',
    cell: (l) =>
      l.seen_at ? <span className="text-muted-foreground">{seenWords(l.seen_by, l.seen_at, today)}</span> : <StateBadge tone="warning">New</StateBadge>,
  },
  {
    id: 'buttons',
    head: '',
    width: '22%',
    cell: (l) => (
      <span className="inline-flex gap-1.5">
        {l.text !== null && (
          <AppButton size="small" onClick={() => onShow(l)}>
            Show the line
          </AppButton>
        )}
        {may && !l.seen_at && (
          <AppButton
            size="small"
            disabled={!canSave}
            onClick={() => void engine.markLineSeen(chosen, l.id).catch((e: unknown) => toastFailure('The line was not marked as seen', e))}
          >
            Mark as seen
          </AppButton>
        )}
      </span>
    ),
  },
]

function LinesTab({ search, may }: { search: string; may: boolean }) {
  const chosen = useChosenMaster()
  const today = useToday()
  const canSave = useCanSave()
  const [shown, setShown] = useState<MasterLine | null>(null)
  return (
    <>
      <Rows query={useQuery(masterLinesQuery(chosen))} search={search} words={(l) => `${l.file} ${l.reason} ${l.text ?? ''}`} what="line" none="Every line was read.">
        {(rows) => <DataTable label="Lines not read" columns={lineColumns(chosen, today, may, canSave, setShown)} rows={rows} rowKey={(l) => l.id} minWidth={900} />}
      </Rows>
      {shown && <LineDialog line={shown} onClose={() => setShown(null)} />}
    </>
  )
}

const TAB =
  'h-10 flex-none rounded-none border-0 px-3 text-muted-foreground data-active:text-foreground after:bg-primary group-data-horizontal/tabs:after:bottom-0'

export type RecordsTab = 'positions' | 'trades' | 'lines'

export function MasterRecords({ master, may, tab, onTab }: { master: MasterView; may: boolean; tab: RecordsTab; onTab: (tab: RecordsTab) => void }) {
  const [search, setSearch] = useState('')
  const isAccount = master.account !== null
  const tabs: { value: RecordsTab; words: string; n: number }[] = [
    { value: 'positions', words: 'Positions', n: master.positions },
    { value: 'trades', words: 'Trades today', n: master.trades_today },
    { value: 'lines', words: isAccount ? 'Not read' : 'Lines not read', n: master.lines_not_read },
  ]
  return (
    <Panel aria-label="What was read" className="shrink-0 grow">
      <Tabs value={tab} onValueChange={(value) => onTab(value as RecordsTab)} className="gap-0">
        <div className="flex flex-wrap items-center justify-between gap-1.5 pr-3.5 pl-1">
          <TabsList variant="line" className="justify-start p-0 group-data-horizontal/tabs:h-10">
            {tabs.map((t) => (
              <TabsTrigger key={t.value} value={t.value} className={TAB}>
                {t.words}{' '}
                <span className={cn('text-[0.6875rem]', t.value === 'lines' && t.n > 0 ? 'text-warning' : 'text-muted-foreground')}>
                  {t.n.toLocaleString('en-IN')}
                </span>
              </TabsTrigger>
            ))}
          </TabsList>
          <SearchBox label={tab === 'lines' ? 'Find a line' : 'Find a contract'} value={search} onChange={setSearch} className="h-7 w-[210px]" />
        </div>
        <TabsContent value="positions" className="text-xs">
          <PositionsTab search={search} isAccount={isAccount} />
        </TabsContent>
        <TabsContent value="trades" className="text-xs">
          <TradesTab search={search} isAccount={isAccount} />
        </TabsContent>
        <TabsContent value="lines" className="text-xs">
          <LinesTab search={search} may={may} />
        </TabsContent>
      </Tabs>
    </Panel>
  )
}
