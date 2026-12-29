// Trades of the account in a dialog, as the broker or a file lists them.
import { Num, Units } from '@/components/app/numbers'
import { Panel } from '@/components/app/page'
import { DataTable, type Column } from '@/components/app/table'
import type { AccountTrade } from '@/lib/engine/account-source'
import { fmtTime, price } from '@/lib/format'

const COLUMNS: Column<AccountTrade & { place: number }>[] = [
  { id: 'at', head: 'Time (IST)', cell: (t) => <Num>{fmtTime(t.at)}</Num> },
  { id: 'contract', head: 'Contract', cell: (t) => <strong className="font-medium">{t.contract}</strong> },
  { id: 'product', head: 'Held as', cell: (t) => t.product.toUpperCase() },
  { id: 'side', head: 'Side', cell: (t) => <span className={t.is_buy ? 'text-success' : 'text-destructive'}>{t.is_buy ? 'Buy' : 'Sell'}</span> },
  { id: 'units', head: 'Quantity', right: true, cell: (t) => <Units n={t.units} /> },
  { id: 'price', head: 'Price (₹)', right: true, cell: (t) => <Num>{price(t.price)}</Num> },
  { id: 'number', head: 'Trade number', cell: (t) => t.number && <Num>{t.number}</Num> },
]
/** A person looks at the newest ones; the page lists all of them after saving. */
const MOST = 200

export function TradeTable({ title, trades }: { title: string; trades: AccountTrade[] }) {
  return (
    <Panel aria-label={title}>
      <h3 className="px-4 py-2 text-xs font-medium">{title}</h3>
      <div className="max-h-60 overflow-y-auto">
        {/* A file may give two trades without a number that are alike in every column. */}
        <DataTable label={title} columns={COLUMNS} rows={trades.slice(0, MOST).map((trade, place) => ({ ...trade, place }))} rowKey={(t) => t.place} minWidth={640} />
      </div>
      {trades.length > MOST && (
        <p className="border-t px-4 py-2 text-2xs text-muted-foreground">
          The newest {MOST} of {trades.length.toLocaleString('en-IN')} are shown
        </p>
      )}
    </Panel>
  )
}
