// Every action with the person, the time and the result. The engine filters and sorts: the records only grow.
import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { UserIcon } from 'lucide-react'
import { StateBadge } from '@/components/app/badges'
import { AppButton } from '@/components/app/button'
import { Refusal } from '@/components/app/note'
import { Loading, Nothing } from '@/components/app/page'
import { ChoicePicker, dayOf, DayPicker, type PickedDay } from '@/components/app/pickers'
import { DataTable, nextSort, SearchBox, useColumns, type Column, type SortState } from '@/components/app/table'
import { useDebounced } from '@/hooks/use-debounced'
import { useToday } from '@/hooks/use-today'
import { brand } from '@/lib/brand'
import { useCanSave } from '@/lib/engine/live'
import { actionsQuery } from '@/lib/engine/queries'
import type { ActionRow, ActionsSort, WhoFilter } from '@/lib/engine/types'
import { whoWords } from '@/lib/engine/words'
import { fmtDayTime, fmtTimeMs, istDay } from '@/lib/format'
import { totalWords, whoFilter, whoValue } from './words'

const columns = (oneDay: boolean): Column<ActionRow, ActionsSort>[] => [
  {
    id: 'time',
    head: 'Time (IST)',
    width: '13%',
    sort: 'time',
    cell: (a) => <span className="font-mono text-[0.78125rem] whitespace-nowrap">{oneDay ? fmtTimeMs(a.at) : fmtDayTime(a.at)}</span>,
  },
  { id: 'who', head: 'Who', width: '11%', sort: 'who', cell: (a) => <span title={a.name ?? undefined}>{whoWords(a)}</span> },
  { id: 'pc', head: 'PC', width: '13%', cell: (a) => a.pc },
  { id: 'action', head: 'Action', width: '20%', sort: 'action', cell: (a) => <span className="font-medium">{a.title}</span> },
  { id: 'details', head: 'Details', cell: (a) => <span className="wrap-anywhere text-muted-foreground">{a.details}</span> },
  {
    id: 'result',
    head: 'Result',
    width: '11%',
    sort: 'result',
    cell: (a) => <StateBadge tone={a.done ? 'ok' : 'bad'}>{a.done ? 'Done' : 'Refused'}</StateBadge>,
  },
]

export function ActionsTab({ day, onDay }: { day: PickedDay; onDay: (day: PickedDay) => void }) {
  const today = useToday()
  const canRead = useCanSave()
  const [who, setWho] = useState<WhoFilter | null>(null)
  const [search, setSearch] = useState('')
  const [sort, setSort] = useState<SortState<ActionsSort>>({ by: 'time', ascending: false })
  const [page, setPage] = useState(0)
  const settled = useDebounced(search, 250)
  const { data, error, isPending, refetch } = useQuery(
    actionsQuery({ day: dayOf(day, today), who, search: settled, sort_by: sort.by, ascending: sort.ascending, page }),
  )
  const { shown, menu } = useColumns('actions', columns(day !== null))
  // A new filter starts at its first page.
  const from =
    <T,>(set: (v: T) => void) =>
    (v: T) => {
      set(v)
      setPage(0)
    }
  const pages = data ? Math.ceil(data.total / data.page_rows) : 0
  const filtered = who !== null || settled !== ''
  return (
    <>
      <div className="flex flex-wrap items-center gap-2 px-4 py-3">
        <DayPicker value={day} onChange={from(onDay)} today={today} first={data?.first_at ? istDay(data.first_at) : undefined} everyDay />
        <ChoicePicker
          label="Who"
          icon={<UserIcon />}
          value={whoValue(who)}
          onChange={from((v: string) => setWho(whoFilter(v)))}
          choices={[
            { value: whoValue(null), words: 'Everyone' },
            { value: whoValue({ kind: 'system' }), words: brand.product },
            ...(data?.people ?? []).map((p) => ({ value: whoValue({ kind: 'person', user_id: p.user_id }), words: `${p.user_id} · ${p.name}` })),
          ]}
        />
        <SearchBox label="Find an action" value={search} onChange={from(setSearch)} className="max-w-[300px] flex-1" />
        <span role="status" className="ml-auto text-muted-foreground">
          {data && totalWords(data.total, sort)}
        </span>
        {menu}
      </div>
      {error && canRead && (
        <div className="px-4 pb-4">
          <Refusal error={error} title="The actions could not be read" onRetry={() => void refetch()} />
        </div>
      )}
      {isPending && <Loading rows={8} />}
      {data &&
        (data.rows.length > 0 ? (
          <DataTable
            label="Actions"
            columns={shown}
            rows={data.rows}
            rowKey={(a) => a.action_id}
            sort={sort}
            onSort={(by) => {
              setSort(nextSort(sort, by, by !== 'time'))
              setPage(0)
            }}
            minWidth={860}
          />
        ) : (
          <Nothing>{filtered ? 'No action fits these filters.' : 'Nothing was done on this day.'}</Nothing>
        ))}
      {data && pages > 1 && (
        <div className="flex items-center justify-end gap-2 border-t px-4 py-2">
          <span className="mr-auto text-muted-foreground">
            Page {data.page + 1} of {pages}
          </span>
          <AppButton size="small" disabled={page === 0} onClick={() => setPage(page - 1)}>
            Page before
          </AppButton>
          <AppButton size="small" disabled={page + 1 >= pages} onClick={() => setPage(page + 1)}>
            Next page
          </AppButton>
        </div>
      )}
    </>
  )
}
