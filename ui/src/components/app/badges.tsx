// A state in words on its tone, and the TEST or LIVE that every screen carries.
import type { ReactNode } from 'react'
import { Badge } from '@/components/ui/badge'
import type { Mark, Mode } from '@/lib/engine/types'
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

/** A name with its state, in the row of them below the head of a page. */
export function Chip({ name, tone, children }: { name: string; tone: Tone; children: ReactNode }) {
  return (
    <span className="inline-flex min-h-7 items-center gap-2 rounded-md border bg-card pr-[5px] pl-2.5">
      {name}
      <StateBadge tone={tone}>{children}</StateBadge>
    </span>
  )
}

const MODE = {
  test: { words: 'TEST', about: 'TEST: orders are pretend, nothing goes to the broker', look: 'border-dashed border-input bg-muted' },
  live: { words: 'LIVE', about: 'LIVE: real orders go to the broker', look: 'border-destructive bg-destructive text-background' },
}

export function ModeBadge({ mode }: { mode: Mode }) {
  const { words, about, look } = MODE[mode]
  return (
    <strong title={about} className={cn('inline-flex h-[26px] items-center rounded-md border-[1.5px] px-3 text-2xs font-semibold tracking-[0.06em]', look)}>
      {words}
    </strong>
  )
}
