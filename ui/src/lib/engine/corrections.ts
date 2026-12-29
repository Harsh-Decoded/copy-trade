// The commands of the Positions page and what they answer: the master and its clients side by side, and the orders that
// put a difference right. Units have a sign: above zero bought, below zero sold. Prices and results are exact rupees.
import { queryOptions } from '@tanstack/react-query'
import { call } from './api'
import type { Product } from './types'

/** Why a client waits until the master is out of a contract. */
export type WaitsFor = 'missed' | 'recounted' | 'closed_by_hand' | 'closed_at_limit' | 'joined_later'

export type Standing =
  | { is: 'matches' }
  | { is: 'missing'; units: number }
  | { is: 'too_many'; units: number }
  | { is: 'wrong_side'; units: number }
  | { is: 'count_differs'; counted: number }
  | { is: 'waits'; why: WaitsFor }
  | { is: 'on_its_way' }
  | { is: 'not_read' }
  | { is: 'not_listed' }
  | { is: 'not_mirrored' }
  | { is: 'clients_own' }

export type PositionRow = {
  /** Names the contract and the product in a command. */
  key: string
  /** The client opened it alone. */
  is_own: boolean
  contract: string
  product: Product
  /** Null when it is not mirrored to this client. */
  should: number | null
  /** What the client had at the last reading; null before the first one. */
  has: number | null
  /** What the app opened for the client and does not know to be closed. */
  counted: number
  average: string | null
  last_price: string | null
  result: string | null
  standing: Standing
}

export type ClientPositions = {
  id: number
  name: string
  account: string
  size: string
  read_at: string | null
  /** Set while the broker's positions of this client cannot be used. */
  not_read: { since: string | null; words: string } | null
  total: string | null
  rows: PositionRow[]
  /** Rows of the broker that have no place here, such as currency or a contract outside today's list. */
  not_shown: number
}

export type MasterDifference = { key: string; contract: string; product: Product; counted: number; at_broker: number }

export type PositionsView = {
  mode: 'test' | 'live'
  masters: { id: number; name: string }[]
  /** The master whose clients are shown. */
  master_id: number | null
  /** Every contract that is compared; a position that a client opened alone is only in its own rows. */
  rows: { key: string; contract: string; product: Product; units: number }[]
  clients: ClientPositions[]
  total: string | null
  /** A client of any master has something for "Close all positions". */
  is_any_open: boolean
  master_differs: { log_in: string; read_at: string; rows: MasterDifference[] } | null
}

/** What a button asks for: one contract of one client, one contract of all, all of one client, or everything. Without a
 * master it is for the clients of every one. */
export type Ask = { what: 'correct' | 'close'; master_id: number | null; client_id: number | null; key: string | null }

export type OrderPreview = {
  side: 'buy' | 'sell'
  units: number
  lots: number
  /** More than one when the exchange takes less in one order. */
  orders: number
  limit: string
  last_price: string
}

export type Line = {
  master_id: number
  client_id: number
  client: string
  account: string
  size: string
  key: string
  contract: string
  product: Product
  master: number
  from: number
  to: number
  standing: Standing
  result: string | null
  /** Null when only the app's count is set right. */
  order: OrderPreview | null
  /** Why nothing can be sent for it. */
  refused: string | null
}

export type Preview = { mode: 'test' | 'live'; read_at: string; lines: Line[] }

export type Confirmed = Pick<Line, 'client_id' | 'key' | 'from' | 'to'>
/** `changed`: the client has something else than was confirmed, so nothing was sent. */
export type Sent = { client_id: number; key: string; outcome: 'sent' | 'count_set' | 'changed' | 'not_sent'; words: string | null }

export const correctionCalls = {
  positions: (master_id: number | null) => call<PositionsView>('positions_overview', { masterId: master_id }),
  /** How many positions of all clients are not what they should be. */
  differences: () => call<number>('positions_differences'),
  readAgain: () => call<void>('positions_read_again'),
  preview: (ask: Ask) => call<Preview>('positions_preview', { ask }),
  /** `mode` as the person saw it: what was confirmed in TEST never becomes a real order. */
  send: (what: Ask['what'], mode: Preview['mode'], lines: Confirmed[]) => call<Sent[]>('positions_send', { what, mode, lines }),
  /** "I closed this myself": no order. */
  forget: (client_id: number, key: string, counted: number) => call<void>('positions_forget', { clientId: client_id, key, counted }),
  takeOver: (master_id: number, rows: MasterDifference[]) => call<void>('positions_take_over', { masterId: master_id, rows }),
}

/** Prices move all the time; the engine tells about everything else. */
export const PRICES_AGAIN_MS = 2_000

export const positionsQuery = (master_id: number | null) =>
  queryOptions({
    queryKey: ['positions', master_id],
    queryFn: () => correctionCalls.positions(master_id),
    refetchInterval: PRICES_AGAIN_MS,
  })

/** For the menu, which is open all day. */
const DIFFERENCES_AGAIN_MS = 5_000

export const differencesQuery = queryOptions({
  queryKey: ['positions', 'differences'],
  queryFn: correctionCalls.differences,
  refetchInterval: DIFFERENCES_AGAIN_MS,
})
