// The state of the shell and the engine's events, kept current in the window. The shell only says that something
// changed; the window then asks again, so there is one source for every value. A new person never sees what the last
// one read: what was read is forgotten when the person changes.
import { QueryClient } from '@tanstack/react-query'
import { listen } from '@tauri-apps/api/event'
import { colours } from '../colours'
import { toMs } from '../format'
import { playAlert } from '../sound'
import { createStore, useStore } from '../store'
import { engine } from './api'
import type { OfficePc } from './office'
import type { AppState, DatabaseHealth, EngineEvent, Me, Mode } from './types'

/** The engine tells about every change, so nothing is read again on focus and a failure is not retried blindly. */
export const queries = new QueryClient({ defaultOptions: { queries: { retry: false, refetchOnWindowFocus: false } } })

const state = createStore<AppState | null>(null)
const database = createStore<DatabaseHealth | null>(null)
/** Since when the database is back after it was away while this window was open. */
const back = createStore<string | null>(null)

/** The question before Quit, asked by the tray icon. */
const quitAsked = createStore(false)

const meOf = (s: AppState | null): Me | null => (s?.state === 'ready' ? s.me : null)

function acceptDatabase(next: DatabaseHealth) {
  const now = database.get()
  if (now && toMs(next.since) < toMs(now.since)) return
  database.set(next)
  if (now?.state === 'down' && next.state === 'up') {
    back.set(next.since)
    void queries.invalidateQueries()
  }
}

function acceptState(next: AppState) {
  const now = state.get()
  if (now && next.revision < now.revision) return
  const me = meOf(next)
  if (meOf(now)?.user_id !== me?.user_id || meOf(now)?.right !== me?.right) queries.clear()
  // What was missed while the main PC was away.
  else if (officeOf(now)?.lost_since && !officeOf(next)?.lost_since) void queries.invalidateQueries()
  if (me) colours.use(me.colours)
  if (next.state === 'ready') acceptDatabase(next.health.database)
  else database.set(null)
  state.set(next)
}

const officeOf = (s: AppState | null): OfficePc | null => (s?.state === 'ready' ? s.office : null)

const readAgain = async () => acceptState(await engine.appState())

function onEvent(event: EngineEvent) {
  switch (event.kind) {
    case 'health':
      acceptDatabase(event.health.database)
      return
    case 'actions_changed':
      void queries.invalidateQueries({ queryKey: ['actions'] })
      void queries.invalidateQueries({ queryKey: ['dashboard'] })
      return
    case 'users_changed':
      void queries.invalidateQueries({ queryKey: ['users'] })
      void queries.invalidateQueries({ queryKey: ['dashboard'] })
      return
    case 'master_changed':
      void queries.invalidateQueries({ queryKey: ['master'] })
      // They show what the master holds.
      void queries.invalidateQueries({ queryKey: ['market-data'] })
      void queries.invalidateQueries({ queryKey: ['instruments'] })
      void queries.invalidateQueries({ queryKey: ['positions'] })
      return
    case 'accounts_changed':
      void queries.invalidateQueries({ queryKey: ['accounts'] })
      void queries.invalidateQueries({ queryKey: ['mirroring', 'dashboard'] })
      // They list the clients.
      void queries.invalidateQueries({ queryKey: ['risk'] })
      void queries.invalidateQueries({ queryKey: ['positions'] })
      return
    case 'risk_changed':
      void queries.invalidateQueries({ queryKey: ['risk'] })
      void queries.invalidateQueries({ queryKey: ['positions'] })
      return
    case 'market_data_changed':
      void queries.invalidateQueries({ queryKey: ['market-data'] })
      void queries.invalidateQueries({ queryKey: ['instruments'] })
      return
    case 'prices_changed':
      void queries.invalidateQueries({ queryKey: ['market-data'] })
      void queries.invalidateQueries({ queryKey: ['mirroring', 'dashboard'] })
      return
    case 'mirroring_changed':
      void queries.invalidateQueries({ queryKey: ['mirroring'] })
      void queries.invalidateQueries({ queryKey: ['positions'] })
      void queries.invalidateQueries({ queryKey: ['risk'] })
      // Whether a master can be changed.
      void queries.invalidateQueries({ queryKey: ['master', 'overview'] })
      return
    case 'problems_changed':
      void queries.invalidateQueries({ queryKey: ['problems'] })
      void queries.invalidateQueries({ queryKey: ['mirroring', 'dashboard'] })
      return
    case 'alert':
      // The message of Windows brings its own sound.
      if (event.plays_sound && !event.shows_message) playAlert()
      return
    case 'daily_changed':
      void queries.invalidateQueries({ queryKey: ['daily'] })
      return
    case 'office_changed':
      void queries.invalidateQueries({ queryKey: ['office'] })
  }
}

/** Call once before the first render. Rejects when the page is not inside the desktop window. */
export async function startLive() {
  // Listening comes first, so no change between the answer and the listening is missed.
  await listen('app-state', () => void readAgain())
  await listen<EngineEvent>('engine-event', (e) => onEvent(e.payload))
  await listen('ask-quit', () => quitAsked.set(true))
  await readAgain()
}

const USED_EVERY_MS = 60_000

/** Tells the engine that the person uses the window (12 hours without use log out), at most once a minute. */
export function watchUse() {
  let told = 0
  const used = () => {
    const now = Date.now()
    if (now - told < USED_EVERY_MS || !meOf(state.get())) return
    told = now
    void engine.used()
  }
  for (const kind of ['keydown', 'pointerdown', 'pointermove', 'wheel']) window.addEventListener(kind, used, { passive: true })
}

export const useAppState = (): AppState | null => useStore(state)

/** The logged-in person. Only for what is shown after the log in. */
export function useMe(): Me {
  const me = meOf(useStore(state))
  if (!me) throw new Error('nobody is logged in')
  return me
}

/** TEST or LIVE. Only while the engine runs. */
export function useMode(): Mode {
  const now = useStore(state)
  if (now?.state !== 'ready') throw new Error('the engine does not run')
  return now.mode
}

/** The connection of this window when it runs on an office PC; null on the main PC. */
export const useOffice = (): OfficePc | null => officeOf(useStore(state))

/** The database's state; null until the engine runs. */
export const useDatabase = (): DatabaseHealth | null => useStore(database)
/** Buttons that change something are off while the database is away: nothing could be saved. */
export const useCanSave = (): boolean => useStore(database)?.state === 'up'
export const useDatabaseBack = (): string | null => useStore(back)
export const useQuitAsked = (): [boolean, () => void] => [useStore(quitAsked), () => quitAsked.set(false)]
