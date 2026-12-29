// What a test read of an XTS account found, before anything is saved: compare it with the dealer software.
import { useState, type ReactNode } from 'react'
import { AppButton } from '@/components/app/button'
import { AppDialog } from '@/components/app/dialog'
import { Banner } from '@/components/app/note'
import { Signed, Units } from '@/components/app/numbers'
import { Panel } from '@/components/app/page'
import { DataTable, type Column } from '@/components/app/table'
import type { AccountPosition, AccountRead } from '@/lib/engine/account-source'
import { count, fmtClock } from '@/lib/format'
import { TradeTable } from './TradeTable'
import { accountSummary, inFilesWords } from './words'

const HELD: Column<AccountPosition>[] = [
  { id: 'contract', head: 'Contract', cell: (p) => <strong className="font-medium">{p.contract}</strong> },
  { id: 'product', head: 'Held as', cell: (p) => p.product.toUpperCase() },
  { id: 'earlier', head: 'From earlier days', right: true, cell: (p) => <Signed n={p.earlier_days} /> },
  { id: 'bought', head: 'Bought today', right: true, cell: (p) => <Units n={p.bought_today} /> },
  { id: 'sold', head: 'Sold today', right: true, cell: (p) => <Units n={p.sold_today} /> },
  { id: 'now', head: 'Holds now', right: true, cell: (p) => <Signed n={p.now} className="font-semibold" /> },
]

function NotRead({ read }: { read: AccountRead }) {
  const more = read.not_read - read.lines.length
  return (
    <Panel aria-label="Rows not read">
      <h3 className="px-4 py-2 text-xs font-medium">Rows not read</h3>
      <ul className="max-h-48 overflow-y-auto border-t">
        {read.lines.map((line, place) => (
          <li key={place} className="border-b px-4 py-2 last:border-b-0">
            {line.segment && `${line.segment}: `}
            {line.reason}
            {line.text && <div className="font-mono text-2xs break-all text-muted-foreground">{line.text}</div>}
          </li>
        ))}
      </ul>
      {more > 0 && <p className="border-t px-4 py-2 text-2xs text-muted-foreground">And {count(more, 'more row')}</p>}
    </Panel>
  )
}

export function AccountReadDialog({
  read,
  busy = false,
  back = 'Back',
  onBack,
  action,
}: {
  read: AccountRead
  busy?: boolean
  back?: string
  onBack: () => void
  /** The button that goes on with what was read. */
  action?: ReactNode
}) {
  const [showTrades, setShowTrades] = useState(false)
  const { tone, title, text } = accountSummary(read)
  const inFiles = inFilesWords(read.in_files_of, read.account)
  const trades = count(read.trades, 'trade')
  return (
    <AppDialog
      title={`Test read: XTS account ${read.account}`}
      about={`Read at ${fmtClock(read.at)} through ${read.log_in}. No order was sent.`}
      width={780}
      busy={busy}
      onClose={onBack}
      buttons={
        <>
          <AppButton kind="quiet" disabled={busy} onClick={onBack}>
            {back}
          </AppButton>
          {read.rows.length > 0 && (
            <AppButton disabled={busy} onClick={() => setShowTrades(!showTrades)}>
              {showTrades ? `Hide the ${trades}` : `Show the ${trades}`}
            </AppButton>
          )}
          {action}
        </>
      }
    >
      <Banner tone={tone} title={title}>
        {text}
      </Banner>
      {inFiles && (
        <Banner tone="warning" title="This account is in the trade files already">
          {inFiles}
        </Banner>
      )}
      {read.lines.length > 0 && <NotRead read={read} />}
      {read.positions.length > 0 ? (
        <Panel aria-label="What the master would hold">
          <h3 className="px-4 py-2 text-xs font-medium">What the master would hold: compare this with the dealer software</h3>
          <div className="max-h-72 overflow-y-auto">
            <DataTable label={`What ${read.account} would hold`} columns={HELD} rows={read.positions} rowKey={(p) => `${p.contract} ${p.product}`} minWidth={640} />
          </div>
        </Panel>
      ) : (
        <p>The broker lists no position of {read.account}.</p>
      )}
      {showTrades && <TradeTable title={`Trades of ${read.account} today`} trades={read.rows} />}
      {read.other_segments > 0 && <p className="text-2xs text-muted-foreground">{count(read.other_segments, 'trade')} in other segments would not be counted.</p>}
      <p className="text-2xs text-muted-foreground">
        “From earlier days” comes from the broker’s own list of positions. It does not name shares of earlier days, so shares count from today. A test read changes nothing.
      </p>
    </AppDialog>
  )
}
