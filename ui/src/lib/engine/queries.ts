// What the pages read from the engine. The keys are those lib/engine/live.ts reads again on a change.
import { infiniteQueryOptions, keepPreviousData, queryOptions } from '@tanstack/react-query'
import { engine } from './api'
import type { ActionsQuery, FileKind, InstrumentsQuery, LogQuery } from './types'

/** `today` is part of the key: the latest actions are those of the day. */
export const dashboardQuery = (today: string) => queryOptions({ queryKey: ['dashboard', today], queryFn: engine.dashboard })

export const usersQuery = queryOptions({ queryKey: ['users'], queryFn: engine.users })

export const actionsQuery = (query: ActionsQuery) =>
  queryOptions({ queryKey: ['actions', query], queryFn: () => engine.actions(query), placeholderData: keepPreviousData })

const LOG_AGAIN_MS = 5_000

/** The app log from its newest line back. The engine does not tell about new lines, so the first page asks again. */
export const appLogQuery = (query: Omit<LogQuery, 'before'>) =>
  infiniteQueryOptions({
    queryKey: ['app-log', query],
    queryFn: ({ pageParam }) => engine.appLog({ ...query, before: pageParam }),
    initialPageParam: null as number | null,
    getNextPageParam: (page) => page.older,
    placeholderData: keepPreviousData,
    refetchInterval: ({ state }) => ((state.data?.pages.length ?? 0) > 1 ? false : LOG_AGAIN_MS),
  })

/** The engine tells about every new trade; the clock alone also changes the light, such as at 09:30 without a file. */
const CLOCK_AGAIN_MS = 5_000

export const masterQuery = queryOptions({ queryKey: ['master', 'overview'], queryFn: engine.master, refetchInterval: CLOCK_AGAIN_MS })
export const masterPositionsQuery = queryOptions({ queryKey: ['master', 'positions'], queryFn: engine.masterPositions })
export const masterTradesQuery = queryOptions({ queryKey: ['master', 'trades'], queryFn: engine.masterTrades })
export const masterLinesQuery = queryOptions({ queryKey: ['master', 'lines'], queryFn: engine.masterLines })

/** The clock alone also changes the lights and what counts as old. */
export const accountsQuery = queryOptions({ queryKey: ['accounts'], queryFn: engine.accounts, refetchInterval: CLOCK_AGAIN_MS })
export const marketDataQuery = queryOptions({ queryKey: ['market-data'], queryFn: engine.marketData, refetchInterval: CLOCK_AGAIN_MS })
export const instrumentsQuery = (query: InstrumentsQuery) =>
  queryOptions({ queryKey: ['instruments', query], queryFn: () => engine.instruments(query), placeholderData: keepPreviousData })

/** What a folder holds, while a person sets a source up. Looked at again each time the form opens. */
export const folderQuery = (kind: FileKind, folder: string) =>
  queryOptions({
    queryKey: ['master-folder', kind, folder],
    queryFn: () => engine.lookAtMasterFolder(kind, folder),
    enabled: folder.trim() !== '',
    gcTime: 0,
  })
