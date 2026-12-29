// What each segment of a source says today, for trade files and for an XTS account.
import { StateBadge, markTone } from '@/components/app/badges'
import { Num } from '@/components/app/numbers'
import { DataTable, type Column } from '@/components/app/table'
import type { SegmentView } from '@/lib/engine/types'

const columns = (state: string): Column<SegmentView>[] => [
  { id: 'segment', head: 'Segment', width: '26%', cell: (s) => s.name },
  { id: 'trades', head: 'Trades', width: '14%', right: true, cell: (s) => s.trades !== null && <Num>{s.trades.toLocaleString('en-IN')}</Num> },
  { id: 'last', head: 'Last trade (IST)', width: '24%', cell: (s) => s.last_trade && <Num>{s.last_trade}</Num> },
  { id: 'file', head: state, cell: (s) => <StateBadge tone={markTone(s.mark)}>{s.mark.words}</StateBadge> },
]

export function SegmentTable({ label, state, segments }: { label: string; state: string; segments: SegmentView[] }) {
  return <DataTable label={label} columns={columns(state)} rows={segments} rowKey={(s) => s.segment} minWidth={420} />
}
