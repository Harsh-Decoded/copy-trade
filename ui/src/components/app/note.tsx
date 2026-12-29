// A message on its tone with an icon: what stopped, what is locked, why a request was refused.
import type { ReactNode } from 'react'
import { CircleCheckIcon, CircleMinusIcon, CircleXIcon, InfoIcon, TriangleAlertIcon } from 'lucide-react'
import { EngineError } from '@/lib/engine/api'
import { cn } from '@/lib/utils'
import { AppButton } from './button'

export function Note({ tone, title, children, className }: { tone: 'bad' | 'info'; title: string; children?: ReactNode; className?: string }) {
  const Icon = tone === 'bad' ? CircleXIcon : InfoIcon
  return (
    <div
      role={tone === 'bad' ? 'alert' : 'status'}
      className={cn(
        'flex gap-2.5 rounded-lg border px-3 py-2.5',
        tone === 'bad' ? 'border-destructive/50 bg-destructive/10' : 'border-primary/50 bg-primary/10',
        className,
      )}
    >
      <Icon aria-hidden="true" className={cn('mt-0.5 size-4 shrink-0', tone === 'bad' ? 'text-destructive' : 'text-primary')} />
      <div className="min-w-0">
        <strong className={cn('font-medium', tone === 'bad' ? 'text-destructive' : 'text-primary')}>{title}</strong>
        {children && <div className="break-words">{children}</div>}
      </div>
    </div>
  )
}

const BANNER = {
  neutral: { Icon: CircleMinusIcon, box: 'border-input', icon: 'text-muted-foreground' },
  ok: { Icon: CircleCheckIcon, box: 'border-success bg-success/14', icon: 'text-success' },
  warning: { Icon: TriangleAlertIcon, box: 'border-warning bg-warning/14', icon: 'text-warning' },
  bad: { Icon: CircleXIcon, box: 'border-destructive bg-destructive/14', icon: 'text-destructive' },
}

/** What a person must know or decide, across the page or a dialog, with the button for it at the right. */
export function Banner({ tone, title, children, end }: { tone: keyof typeof BANNER; title: string; children: ReactNode; end?: ReactNode }) {
  const { Icon, box, icon } = BANNER[tone]
  return (
    <div role={tone === 'bad' ? 'alert' : 'status'} className={cn('flex flex-wrap items-center gap-2.5 rounded-[10px] border px-3.5 py-2.5', box)}>
      <Icon aria-hidden="true" className={cn('size-[18px] shrink-0', icon)} />
      <div className="min-w-0 flex-[1_1_360px]">
        <strong className="font-semibold">{title}</strong>
        <div className="break-words">{children}</div>
      </div>
      {end}
    </div>
  )
}

/** The first digits of a trace id, as the check screen writes its number for support. */
const supportNumber = (traceId: string) => `${traceId.slice(0, 4)}-${traceId.slice(4, 8)}`

/** Why the engine refused a request, with the number that finds it in the app log. */
export function Refusal({ error, title = 'This was not done', onRetry }: { error: unknown; title?: string; onRetry?: () => void }) {
  if (!error) return null
  return (
    <Note tone="bad" title={title}>
      {error instanceof Error ? error.message : String(error)}
      {error instanceof EngineError && (
        <span className="text-muted-foreground">
          {' '}
          Number for support: <span className="font-mono">{supportNumber(error.problem.trace_id)}</span>
        </span>
      )}
      {onRetry && (
        <div className="mt-2">
          <AppButton size="small" onClick={onRetry}>
            Retry
          </AppButton>
        </div>
      )}
    </Note>
  )
}
