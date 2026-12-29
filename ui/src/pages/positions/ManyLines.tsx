// The orders of one question: one line each with a tick, or one line for each client when everything is closed.
import { Checkbox } from '@/components/ui/checkbox'
import { Num, Rupees } from '@/components/app/numbers'
import { Panel } from '@/components/app/page'
import { DataTable, type Column } from '@/components/app/table'
import type { Ask, Line } from '@/lib/engine/corrections'
import { signed } from '@/lib/format'
import { SideTag } from './parts'
import { byClient, lineKey, ordersOf, standingWords } from './words'

const ABOUT = {
  correct:
    'Orders that make a position smaller go first. Each order goes on its own: when one fails, the others still go. “Too many” can also be the client’s own trade, which the app cannot tell apart in the same contract.',
  close: 'Each order goes on its own: when one fails, the others still go. The positions stay closed until the master is out of the contract. “Correct” brings one back earlier.',
}

export function ManyLines({ what, lines, left, onLeft }: { what: Ask['what']; lines: Line[]; left: ReadonlySet<string>; onLeft: (left: ReadonlySet<string>) => void }) {
  const flip = (line: Line, on: boolean) => {
    const next = new Set(left)
    if (on) next.delete(lineKey(line))
    else next.add(lineKey(line))
    onLeft(next)
  }
  const columns: Column<Line>[] = [
    {
      id: 'tick',
      head: ' ',
      width: '4%',
      cell: (l) => (
        <Checkbox
          checked={!l.refused && !left.has(lineKey(l))}
          disabled={!!l.refused}
          onCheckedChange={(on) => flip(l, on)}
          onKeyDown={(e) => {
            // The stock tick presses the button of the form on Enter, and that one sends the orders.
            if (e.key !== 'Enter') return
            e.preventBaseUIHandler()
            e.preventDefault()
          }}
          aria-label={`${l.client}, ${l.contract}`}
        />
      ),
    },
    { id: 'client', head: 'Client', cell: (l) => l.client },
    {
      id: 'order',
      head: 'Order',
      cell: (l) =>
        l.order ? (
          <span className="whitespace-nowrap">
            <SideTag side={l.order.side} /> <Num>{l.order.units.toLocaleString('en-IN')}</Num>
          </span>
        ) : (
          <span className="text-muted-foreground">none</span>
        ),
    },
    { id: 'contract', head: 'Contract', cell: (l) => l.contract },
    { id: 'position', head: 'Position', cell: (l) => <Num>{`${signed(l.from)} → ${signed(l.to)}`}</Num> },
    { id: 'why', head: 'Why', cell: (l) => <span className={l.refused ? 'text-destructive' : 'text-muted-foreground'}>{l.refused ?? (what === 'correct' ? (l.to === 0 ? 'The master is out' : standingWords(l.standing).words) : '')}</span> },
  ]
  const hasWhy = what === 'correct' || lines.some((l) => l.refused)
  return (
    <>
      <Panel aria-label="Orders" className="[&_tr:first-child]:border-t-0">
        <DataTable label="Orders" columns={hasWhy ? columns : columns.slice(0, -1)} rows={lines} rowKey={lineKey} minWidth={700} />
      </Panel>
      <p className="text-2xs text-muted-foreground">{ABOUT[what]}</p>
    </>
  )
}

type OfClient = { id: string; client: string; positions: number; orders: number; result: string | null; refused: number }

const TOGETHER = 'together'

/** Decimals added as whole paise, so nothing goes through a binary fraction. */
function sum(results: (string | null)[]): string | null {
  if (results.some((r) => r === null)) return null
  const paise = results.reduce((n, r) => n + BigInt(r!.replace('.', '')), 0n)
  const digits = (paise < 0n ? -paise : paise).toString().padStart(3, '0')
  return `${paise < 0n ? '-' : ''}${digits.slice(0, -2)}.${digits.slice(-2)}`
}

const together = (id: string, client: string, lines: Line[]): OfClient => ({
  id,
  client,
  positions: lines.length,
  orders: ordersOf(lines),
  result: sum(lines.map((l) => l.result)),
  refused: lines.filter((l) => l.refused).length,
})

export function OneClientEach({ lines }: { lines: Line[] }) {
  const clients = byClient(lines, (l) => l.client_id)
  const rows = [...clients.map((of) => together(`${of[0]!.client_id}`, of[0]!.client, of)), ...(clients.length > 1 ? [together(TOGETHER, 'Together', lines)] : [])]
  const columns: Column<OfClient>[] = [
    { id: 'client', head: 'Client', cell: (r) => (r.id === TOGETHER ? <strong className="font-medium">Together</strong> : r.client) },
    { id: 'positions', head: 'Positions', right: true, cell: (r) => <Num>{r.positions}</Num> },
    { id: 'orders', head: 'Orders', right: true, cell: (r) => <Num>{r.orders}</Num> },
    { id: 'result', head: 'Result today', right: true, cell: (r) => <Rupees exact={r.result} /> },
  ]
  const refused = lines.filter((l) => l.refused)
  return (
    <>
      <Panel aria-label="Positions of each client" className="[&_tr:first-child]:border-t-0">
        <DataTable label="Positions of each client" columns={columns} rows={rows} rowKey={(r) => r.id} minWidth={400} />
      </Panel>
      {refused.length > 0 && (
        <ul className="flex list-disc flex-col gap-[3px] pl-[18px] text-2xs text-destructive">
          {refused.map((l) => (
            <li key={lineKey(l)}>
              {l.client}, {l.contract}: {l.refused}
            </li>
          ))}
        </ul>
      )}
      <p className="text-2xs text-muted-foreground">
        Positions the clients opened on their own are not touched. Mirroring goes on: a new trade of the master in another contract is still
        mirrored. Press Pause first if nothing new should open.
      </p>
    </>
  )
}
