// The result of a client between its two limits: zero in the middle, the loss to the left, the profit to the right, and
// a dashed line where the app warns. The numbers beside it say the same.
import type { ClientRisk } from '@/lib/engine/risk'
import { cn } from '@/lib/utils'
import { used, WARN_AT } from './words'

export function Meter({ client }: { client: ClientRisk }) {
  const isWatched = client.state.is !== 'no_limits' && client.state.is !== 'not_watched'
  const hasLoss = isWatched && client.loss_now !== null
  const hasProfit = isWatched && client.profit_now !== null
  const fill = isWatched ? used(client) : null
  const isNear = client.state.is === 'near'
  return (
    <div aria-hidden="true" className="relative flex h-[18px] w-full min-w-[120px] overflow-hidden rounded-sm bg-muted">
      <span className={cn('flex-1', hasLoss && 'bg-destructive/20')} />
      <span className={cn('flex-1', hasProfit && 'bg-success/20')} />
      {hasLoss && <span className="absolute inset-y-0 border-l border-dashed border-muted-foreground" style={{ left: `${(1 - WARN_AT) * 50}%` }} />}
      {fill && (
        <span
          className={cn('absolute inset-y-1 rounded-[2px]', isNear ? 'bg-warning' : fill.side === 'loss' ? 'bg-destructive' : 'bg-success')}
          style={{ [fill.side === 'loss' ? 'right' : 'left']: '50%', width: `${fill.part * 50}%` }}
        />
      )}
      <span className="absolute inset-y-0 left-1/2 -ml-px w-0.5 bg-foreground" />
    </div>
  )
}
