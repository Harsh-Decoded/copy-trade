// What the Positions page says about the master and its clients.
import type { Tone } from '@/components/app/badges'
import type { Ask, ClientPositions, Line, MasterDifference, OrderPreview, PositionRow, PositionsView, Sent, Standing } from '@/lib/engine/corrections'
import { count, fmtClock, price, signed } from '@/lib/format'

export type Words = { tone: Tone; words: string }

/** A person should look at it: red in the table and counted beside Positions. */
export const isDifference = ({ is }: Standing): boolean => is === 'missing' || is === 'too_many' || is === 'wrong_side' || is === 'count_differs'

const units = (n: number) => n.toLocaleString('en-IN')

const WAITS = {
  missed: 'Missed the entry, waits',
  recounted: 'The master’s position was counted again, waits',
  closed_by_hand: 'Closed by hand, waits for the master',
  closed_at_limit: 'Closed at a limit, waits for the master',
  joined_later: 'The master was in before, waits',
} as const

export function standingWords(standing: Standing): Words {
  switch (standing.is) {
    case 'matches':
      return { tone: 'ok', words: 'Matches' }
    case 'missing':
      return { tone: 'bad', words: `${units(standing.units)} missing` }
    case 'too_many':
      return { tone: 'bad', words: `${units(standing.units)} too many` }
    case 'wrong_side':
      return { tone: 'bad', words: `Wrong side, ${units(standing.units)} away` }
    case 'count_differs':
      return { tone: 'bad', words: `The app counts ${signed(standing.counted)}` }
    case 'waits':
      return { tone: standing.why === 'missed' ? 'warning' : 'neutral', words: WAITS[standing.why] }
    case 'on_its_way':
      return { tone: 'warning', words: 'Order on its way' }
    case 'not_read':
      return { tone: 'neutral', words: 'Not read' }
    case 'not_listed':
      return { tone: 'neutral', words: 'Not in today’s contract list' }
    case 'not_mirrored':
      return { tone: 'neutral', words: 'Not mirrored any more' }
    case 'clients_own':
      return { tone: 'neutral', words: 'Opened by the client' }
  }
}

/** A client that waits and should have nothing needs no order, such as one whose share of the master is under one lot. */
export const mayCorrect = ({ standing: s, should }: PositionRow): boolean =>
  should !== null && (isDifference(s) || (s.is === 'waits' && should !== 0))
export const mayClose = ({ standing: s, has }: PositionRow): boolean => !!has && s.is !== 'on_its_way' && s.is !== 'not_read'
/** "I closed this myself" on the row itself: the app still counts it and nothing else can be pressed, because the client has
 * nothing of it and it is not mirrored any more. */
export const isOnlyCounted = (row: PositionRow): boolean => row.counted !== 0 && row.has === 0 && !mayCorrect(row) && row.standing.is !== 'on_its_way'
/** "I closed this myself": where the app counts something, beside Close, and beside Correct once the broker shows less of it. */
export const mayForget = ({ counted, has }: PositionRow, what: Ask['what']): boolean =>
  counted !== 0 && (what === 'close' || (has !== null && Math.abs(has) < Math.abs(counted)))

/** One contract of the master with the row of each client, in the order of the columns. */
export type Compared = PositionsView['rows'][number] & { cells: (PositionRow | undefined)[] }

export const compared = ({ rows, clients }: PositionsView): Compared[] => {
  const byKey = clients.map((c) => new Map(c.rows.map((r) => [r.key, r])))
  return rows.map((row) => ({ ...row, cells: byKey.map((rowsOf) => rowsOf.get(row.key)) }))
}

export const hasDifference = (row: Compared): boolean => row.cells.some((c) => c && isDifference(c.standing))

/** The state of a contract over all clients: the differences first, by name while it is only one. */
export function rowWords(row: Compared, clients: Pick<ClientPositions, 'name' | 'not_read'>[]): Words {
  const cells = row.cells.flatMap((cell, i) => (cell ? [{ cell, name: clients[i]?.name ?? '' }] : []))
  const of = (test: (s: Standing) => boolean) => cells.filter(({ cell }) => test(cell.standing))
  const [different, onTheWay, waiting] = [of(isDifference), of((s) => s.is === 'on_its_way'), of((s) => s.is === 'waits')]
  const [notRead, notListed, notMirrored] = [of((s) => s.is === 'not_read'), of((s) => s.is === 'not_listed'), of((s) => s.is === 'not_mirrored')]
  if (different.length === 1) return { tone: 'bad', words: `${different[0]!.name}: ${lower(standingWords(different[0]!.cell.standing).words)}` }
  if (different.length > 1) return { tone: 'bad', words: `${different.length} clients differ` }
  if (onTheWay.length > 0) return { tone: 'warning', words: onTheWay.length === 1 ? 'Order on its way' : 'Orders on their way' }
  if (notRead.length > 0 || clients.some((c) => c.not_read)) return { tone: 'warning', words: 'Partly read' }
  if (notListed.length > 0) return standingWords({ is: 'not_listed' })
  if (notMirrored.length > 0) {
    const who = notMirrored.length === 1 ? `${notMirrored[0]!.name}:` : `${notMirrored.length} clients:`
    return { tone: 'warning', words: `${who} not mirrored any more` }
  }
  if (waiting.length > 0) return { tone: 'neutral', words: `${count(waiting.length, 'client')} ${waiting.length === 1 ? 'waits' : 'wait'}` }
  // Nobody has it and nobody should, such as a contract that today's list does not name.
  if (cells.every(({ cell }) => cell.should === null && !cell.has)) return { tone: 'neutral', words: 'Not mirrored' }
  return { tone: 'ok', words: 'Matches' }
}

const lower = (words: string) => words.charAt(0).toLowerCase() + words.slice(1)

/** `twice the master's −240`, `0.5x the master's −240`, `the same as the master`, `the master is out`. */
export function whyWords({ to, master, size }: Pick<Line, 'to' | 'master' | 'size'>): string {
  if (master === 0) return 'the master is out'
  if (to === master) return 'the same as the master'
  if (to === master * 2) return `twice the master’s ${signed(master)}`
  return `${size} the master’s ${signed(master)}`
}

export const SIDE = { buy: 'BUY', sell: 'SELL' } as const

/** `4 lots, NRML`; the number of orders when the exchange takes less in one. */
export const lotsWords = ({ lots, orders }: OrderPreview, product: string): string =>
  [count(lots, 'lot'), product.toUpperCase(), ...(orders > 1 ? [`in ${orders} orders`] : [])].join(', ')

export const limitName = ({ side }: OrderPreview): string => (side === 'buy' ? 'Highest price' : 'Lowest price')
export const rupee = (exact: string): string => `₹${price(exact)}`

/** Lines that can go, with orders that make a position smaller first, as they are sent. */
export const ordersOf = (lines: Line[]): number => lines.reduce((n, l) => n + (l.refused ? 0 : (l.order?.orders ?? 0)), 0)

/** The button that sends: it always says how many orders, and that they are real. */
export function sendWords(orders: number, mode: PositionsView['mode']): string {
  if (orders === 0) return 'Set the count, send nothing'
  const kind = mode === 'live' ? 'real' : 'pretend'
  return orders === 1 ? `Send ${kind} order` : `Send ${orders} ${kind} orders`
}

export const lineKey = ({ client_id, key }: { client_id: number; key: string }): string => `${client_id} ${key}`

/** In the order in which the clients first come. */
export function byClient<T>(items: T[], idOf: (item: T) => number): T[][] {
  const groups = new Map<number, T[]>()
  for (const item of items) groups.set(idOf(item), [...(groups.get(idOf(item)) ?? []), item])
  return [...groups.values()]
}

/** The question stays as it was read, and only its prices follow the market: a quantity that has changed is confirmed anew. */
export const withPricesOf = (shown: Line[], now: Line[]): Line[] =>
  shown.map((line) => now.find((l) => lineKey(l) === lineKey(line) && l.from === line.from && l.to === line.to) ?? line)

export type Outcome = Words & { isDone: boolean; todo?: string }

/** What became of a line after it was sent. `clients` have the positions as they are now, undefined before the first reading
 * after the orders. */
export function outcomeOf(what: Ask['what'], line: Line, sent: Sent | undefined, clients: ClientPositions[] | undefined): Outcome {
  if (line.refused) return { tone: 'bad', words: 'Not sent', isDone: false, todo: line.refused }
  if (!sent || sent.outcome === 'not_sent') return { tone: 'bad', words: 'Not sent', isDone: false, todo: sent?.words ?? undefined }
  if (sent.outcome === 'changed') return { tone: 'bad', words: 'Not sent', isDone: false, todo: 'The quantity has changed. Look at it again.' }
  const done: Outcome = { tone: 'ok', words: what === 'close' ? 'Closed' : 'Corrected', isDone: true }
  if (sent.outcome === 'count_set') return done
  const onItsWay: Outcome = { tone: 'warning', words: 'On its way', isDone: false }
  const client = clients?.find((c) => c.id === line.client_id)
  if (!client) return onItsWay
  const now = client.rows.find((r) => r.key === line.key)
  if (now?.standing.is === 'on_its_way' || now?.standing.is === 'not_read') return onItsWay
  if ((now?.has ?? 0) === line.to) return done
  return { tone: 'bad', words: 'Not done', isDone: false, todo: 'The order was not filled. Orders says why.' }
}

/** What a difference between the app and the broker can be. */
export const mayBe = ({ counted }: MasterDifference): string => (counted === 0 ? 'Opened before the first trade file' : 'A trade was moved to or from another account')

/** The line under the heading of the page. */
export function aboutPage(view: PositionsView | undefined): string {
  if (view?.mode !== 'live') return 'Pretend positions of this app. Nothing is read from a client account in TEST. A minus sign means sold.'
  if (view.clients.some((c) => c.not_read)) return 'Not all clients could be read from the broker. A minus sign means sold.'
  return 'Read from the broker in the last 30 seconds. A minus sign means sold.'
}

export function readWords({ read_at, not_read }: ClientPositions, mode: PositionsView['mode']): string {
  if (mode === 'test') return 'Pretend positions.'
  if (not_read) return read_at ? `Last read from the broker at ${fmtClock(read_at)}, not used now.` : 'Not read from the broker yet.'
  return read_at ? `Read from the broker at ${fmtClock(read_at)}.` : ''
}

export const notShownWords = ({ not_shown, name }: Pick<ClientPositions, 'not_shown' | 'name'>): string =>
  `${count(not_shown, 'more row')} of the broker for ${name} ${not_shown === 1 ? 'is' : 'are'} not shown: another segment, a contract outside today’s list, or a row that cannot be read.`
