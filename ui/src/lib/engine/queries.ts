// What the pages read from the engine. The keys are those lib/engine/live.ts reads again on a change.
import { infiniteQueryOptions, keepPreviousData, queryOptions } from '@tanstack/react-query'
import { engine } from './api'
import type { ActionsQuery, LogQuery } from './types'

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
