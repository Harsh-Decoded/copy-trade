// Small pieces that show a trade and its results: the side, a mark of the engine, two lines in one cell.
import type { ReactNode } from 'react'
import { markTone, StateBadge } from '@/components/app/badges'
import type { StepLine } from '@/lib/engine/mirroring'
import type { Mark } from '@/lib/engine/types'
import { cn } from '@/lib/utils'
import { SIDE } from './words'

const COLOUR = { buy: 'bg-primary/14 text-primary', sell: 'bg-warning/14 text-warning', both: 'bg-border text-foreground' }

export function SideTag({ side }: { side: StepLine['side'] }) {
  return <span className={cn('inline-flex min-w-[46px] justify-center rounded-sm px-1.5 text-[0.6875rem] leading-5 font-semibold', COLOUR[side])}>{SIDE[side]}</span>
}

export const MarkBadge = ({ mark }: { mark: Mark }) => <StateBadge tone={markTone(mark)}>{mark.words}</StateBadge>

export function Two({ first, second }: { first: ReactNode; second: ReactNode }) {
  return (
    <div>
      <div>{first}</div>
      <div className="text-2xs leading-4 text-muted-foreground">{second}</div>
    </div>
  )
}
