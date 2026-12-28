// A state in words on its tone, and the TEST badge that every screen carries. LIVE joins in part 6.
import type { ReactNode } from 'react'
import { Badge } from '@/components/ui/badge'
import type { Mark } from '@/lib/engine/types'
import { cn } from '@/lib/utils'

export type Tone = 'ok' | 'warning' | 'bad' | 'neutral'

const TONE: Record<Tone, string> = {
  ok: 'bg-success/14 text-success',
  warning: 'bg-warning/14 text-warning',
  bad: 'bg-destructive/14 text-destructive',
  neutral: 'bg-border text-foreground',
}

/** The tone of the engine's light. */
export function markTone(mark: Mark | undefined): Tone {
  switch (mark?.light) {
    case 'ok':
      return 'ok'
    case 'warn':
      return 'warning'
    case 'bad':
      return 'bad'
    default:
      return 'neutral'
  }
}

export function StateBadge({ tone, children }: { tone: Tone; children: ReactNode }) {
  return <Badge className={cn('px-[7px] text-[0.6875rem]', TONE[tone])}>{children}</Badge>
}

export function ModeBadge() {
  return (
    <strong
      title="TEST: no order goes to any client"
      className="inline-flex h-[26px] items-center rounded-md border-[1.5px] border-dashed border-input bg-muted px-3 text-2xs font-semibold tracking-[0.06em]"
    >
      TEST
    </strong>
  )
}
