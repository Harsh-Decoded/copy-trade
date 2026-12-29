// The app's own log, read from the day's file from its end.
import { useState } from 'react'
import { useInfiniteQuery } from '@tanstack/react-query'
import { FolderIcon } from 'lucide-react'
import { StateBadge } from '@/components/app/badges'
import { AppButton } from '@/components/app/button'
import { Refusal } from '@/components/app/note'
import { Loading, Nothing } from '@/components/app/page'
import { ChoicePicker, dayOf, DayPicker, type PickedDay } from '@/components/app/pickers'
import { DataTable, SearchBox, useColumns, type Column } from '@/components/app/table'
import { useDebounced } from '@/hooks/use-debounced'
import { useToday } from '@/hooks/use-today'
import { engine } from '@/lib/engine/api'
import { useOffice } from '@/lib/engine/live'
import { appLogQuery } from '@/lib/engine/queries'
import type { LogLevelFilter, LogLine } from '@/lib/engine/types'
import { fmtTimeMs } from '@/lib/format'
import { toastFailure } from '@/lib/toast'
import { detailWords, levelWords } from './words'

const LEVELS: { value: LogLevelFilter; words: string }[] = [
  { value: 'info_and_up', words: 'Info and up' },
  { value: 'warnings_and_errors', words: 'Warnings and errors' },
  { value: 'everything', words: 'Everything' },
]

const COLUMNS: Column<LogLine>[] = [
  {
    id: 'time',
    head: 'Time (IST)',
    width: '14%',
    cell: (l) => <span className="font-mono text-[0.78125rem] whitespace-nowrap">{l.at ? fmtTimeMs(l.at) : ''}</span>,
  },
  {
    id: 'level',
    head: 'Level',
    width: '11%',
    cell: (l) => {
      const { words, tone } = levelWords(l.level)
      return tone ? <StateBadge tone={tone}>{words}</StateBadge> : <span className="text-muted-foreground">{words}</span>
    },
  },
  {
    id: 'message',
    head: 'Message',
    cell: (l) =>
      l.unreadable ? (
        <>
          A line that was cut short
          <div className="font-mono text-[0.71875rem] wrap-anywhere text-muted-foreground">{l.text}</div>
        </>
      ) : (
        <>
          {l.message}
          <div className="font-mono text-[0.71875rem] wrap-anywhere text-muted-foreground">{detailWords(l)}</div>
        </>
      ),
  },
]

export function AppLogTab() {
  const today = useToday()
  const [day, setDay] = useState<PickedDay>('today')
  const [level, setLevel] = useState<LogLevelFilter>('info_and_up')
  const [search, setSearch] = useState('')
  const settled = useDebounced(search, 250)
  const log = useInfiniteQuery(appLogQuery({ day: dayOf(day, today), level, search: settled }))
  const { shown, menu } = useColumns('app-log', COLUMNS)
  const lines = log.data?.pages.flatMap((page) => page.lines)
  const first = log.data?.pages[0]?.days.toSorted()[0]
  const isMainPc = useOffice() === null
  const openLogs = () => void engine.openLogFolder().catch((e: unknown) => toastFailure('The log folder did not open', e))
  return (
    <>
      <div className="flex flex-wrap items-center gap-2 px-4 py-3">
        <DayPicker value={day} onChange={setDay} today={today} first={first} everyDay={false} />
        <ChoicePicker label="Level" value={level} onChange={(v) => setLevel(v as LogLevelFilter)} choices={LEVELS} />
        <SearchBox label="Find in the log" value={search} onChange={setSearch} className="max-w-[300px] flex-1" />
        <span className="ml-auto flex gap-2">
          {menu}
          {/* The lines are those of the main PC, and so is their folder. */}
          {isMainPc && (
            <AppButton onClick={openLogs}>
              <FolderIcon />
              Open log folder
            </AppButton>
          )}
        </span>
      </div>
      {log.error && (
        <div className="px-4 pb-4">
          <Refusal error={log.error} title="The log could not be read" onRetry={() => void log.refetch()} />
        </div>
      )}
      {log.isPending && <Loading rows={8} />}
      {lines &&
        (lines.length > 0 ? (
          <DataTable label="App log" columns={shown} rows={lines} rowKey={(l) => l.offset} minWidth={680} />
        ) : (
          <Nothing>{settled ? `No line fits “${settled}”.` : 'No line of this level on this day.'}</Nothing>
        ))}
      {log.hasNextPage && (
        <div className="border-t px-4 py-2 text-center">
          <AppButton size="small" busy={log.isFetchingNextPage} onClick={() => void log.fetchNextPage()}>
            Older lines
          </AppButton>
        </div>
      )}
    </>
  )
}
