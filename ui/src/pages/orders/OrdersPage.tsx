// Orders: every trade of the masters with what each client received. The engine filters: the records only grow.
import { useState } from 'react'
import { useInfiniteQuery } from '@tanstack/react-query'
import { ChevronRightIcon } from 'lucide-react'
import { AppButton } from '@/components/app/button'
import { Tick } from '@/components/app/fields'
import { Refusal } from '@/components/app/note'
import { Num, Units } from '@/components/app/numbers'
import { Loading, Nothing, PageHead, TitledPanel } from '@/components/app/page'
import { dayOf, DayPicker, type PickedDay } from '@/components/app/pickers'
import { DataTable, SearchBox, type Column } from '@/components/app/table'
import { DownloadButton } from '@/components/downloads/DownloadButton'
import { PathPanel } from '@/components/run/PathPanel'
import { MarkBadge, SideTag, Two } from '@/components/run/parts'
import { seconds } from '@/components/run/words'
import { useDebounced } from '@/hooks/use-debounced'
import { useToday } from '@/hooks/use-today'
import { useCanSave } from '@/lib/engine/live'
import { ordersQuery, type OrdersPage as Orders, type StepLine } from '@/lib/engine/mirroring'
import { fmtTime } from '@/lib/format'
import { OnTheirWay } from './OnTheirWay'
import { dayWords, underResult } from './words'

/** Every client that has a result in the loaded lines. */
function clientsOf(pages: Orders[]): Orders['clients'] {
  // Later pages are older: the newest name and size stay.
  const seen = new Map(pages.toReversed().flatMap((p) => p.clients.map((c) => [c.id, c] as const)))
  return [...seen.values()].toSorted((a, b) => a.id - b.id)
}

function columns(clients: Orders['clients'], severalMasters: boolean): Column<StepLine>[] {
  return [
    { id: 'time', head: 'Time (IST)', width: '150px', cell: (s) => <Two first={<Num>{fmtTime(s.traded_at)}</Num>} second={`read ${seconds(s.read_after_ms)} later`} /> },
    {
      id: 'trade',
      head: 'Master trade',
      cell: (s) => (
        <>
          <SideTag side={s.side} /> <Units n={s.units} /> {severalMasters && <span className="text-2xs text-muted-foreground">{s.master}</span>}
          <div className="leading-[17px]">
            {s.contract}{' '}
            <span className="text-muted-foreground">
              at <Num>{s.price}</Num>
            </span>
          </div>
        </>
      ),
    },
    ...clients.map(
      (c): Column<StepLine> => ({
        id: `client-${c.id}`,
        head: c.name,
        under: c.size,
        cell: (s) => {
          const result = s.results.find((r) => r.client_id === c.id)
          if (!result) return null
          const first = result.units > 0 ? <><Units n={result.units} /> <MarkBadge mark={result.mark} /></> : <span className="text-muted-foreground">{result.mark.words}</span>
          return <Two first={first} second={underResult(result)} />
        },
      }),
    ),
    {
      id: 'path',
      head: '',
      width: '48px',
      right: true,
      // The press reaches the row, which opens the path.
      cell: (s) => (
        <button type="button" aria-label={`The whole path of ${s.contract}, ${fmtTime(s.traded_at)}`} className="rounded-sm p-1 text-muted-foreground hover:text-foreground">
          <ChevronRightIcon aria-hidden="true" className="size-4" />
        </button>
      ),
    },
  ]
}

export function OrdersPage() {
  const today = useToday()
  const canRead = useCanSave()
  const [day, setDay] = useState<PickedDay>('today')
  const [text, setText] = useState('')
  const [onlyProblems, setOnlyProblems] = useState(false)
  const [open, setOpen] = useState<number | null>(null)
  const settled = useDebounced(text, 250).trim()
  // Without a day the engine takes today, also when this page is open past midnight.
  const picked = day === 'today' ? null : dayOf(day, today)
  const { data, error, isPending, refetch, fetchNextPage, hasNextPage, isFetchingNextPage } = useInfiniteQuery(ordersQuery({ day: picked, only_problems: onlyProblems, text: settled }))
  const newest = data?.pages[0]
  const steps = data?.pages.flatMap((p) => p.steps) ?? []
  const clients = clientsOf(data?.pages ?? [])
  const isFiltered = onlyProblems || settled !== ''
  return (
    <>
      <PageHead title="Orders" about={newest ? dayWords(newest.counts, newest.mode) : 'What each client received for every trade of the masters.'}>
        <DayPicker value={day} onChange={setDay} today={today} first={newest?.days.at(-1)} everyDay={false} />
        <DownloadButton ticked={['orders', 'trades']} day={picked ?? today} />
      </PageHead>
      {canRead && !data && <Refusal error={error} title="The orders could not be read" onRetry={() => void refetch()} />}
      <OnTheirWay />
      <TitledPanel
        title="What each client received"
        about="Click a line to see its whole path."
        end={
          <div className="flex flex-wrap items-center gap-3">
            <SearchBox label="Contract or client" value={text} onChange={setText} className="w-[200px]" />
            <Tick words="Only problems" checked={onlyProblems} onChange={setOnlyProblems} />
          </div>
        }
      >
        {isPending && <Loading rows={8} />}
        {data &&
          (steps.length > 0 ? (
            <DataTable
              label="What each client received"
              columns={columns(clients, new Set(steps.map((s) => s.master)).size > 1)}
              rows={steps}
              rowKey={(s) => s.id}
              onRow={(s) => setOpen(s.id)}
              minWidth={420 + 160 * clients.length}
            />
          ) : (
            <Nothing>{isFiltered ? 'No trade fits these filters.' : 'No trade of a master on this day.'}</Nothing>
          ))}
        {hasNextPage && (
          <div className="flex justify-center border-t p-2">
            <AppButton size="small" busy={isFetchingNextPage} onClick={() => void fetchNextPage()}>
              Show earlier ones
            </AppButton>
          </div>
        )}
      </TitledPanel>
      {open !== null && <PathPanel id={open} onClose={() => setOpen(null)} />}
    </>
  )
}
