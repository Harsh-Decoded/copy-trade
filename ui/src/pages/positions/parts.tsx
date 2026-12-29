// Small pieces of the Positions page and its dialogs.
import type { ReactNode } from 'react'
import { AppButton } from '@/components/app/button'
import type { Product } from '@/lib/engine/types'
import { cn } from '@/lib/utils'
import { SIDE } from './words'

/** `NIFTY 29 Dec 2026 FUT` with its product, smaller. */
export function ContractName({ contract, product }: { contract: string; product: Product }) {
  return (
    <span className="min-[1440px]:whitespace-nowrap">
      <strong className="font-medium">{contract}</strong> <span className="text-2xs text-muted-foreground">{product.toUpperCase()}</span>
    </span>
  )
}

export function SideTag({ side }: { side: 'buy' | 'sell' }) {
  return (
    <span className={cn('inline-block rounded-sm px-2 text-[0.6875rem] leading-5 font-semibold', side === 'buy' ? 'bg-primary/14 text-primary' : 'bg-warning/14 text-warning')}>
      {SIDE[side]}
    </span>
  )
}

/** The facts of one order, one line each: what a person reads before they confirm. */
export function Facts({ facts }: { facts: [name: string, value: ReactNode][] }) {
  return (
    <dl>
      {facts.map(([name, value]) => (
        <div key={name} className="flex items-baseline justify-between gap-4 border-b py-2">
          <dt className="shrink-0 text-muted-foreground">{name}</dt>
          <dd className="min-w-0 text-right font-medium">{value}</dd>
        </div>
      ))}
    </dl>
  )
}

export const Quiet = ({ children }: { children: ReactNode }) => <span className="font-normal text-muted-foreground">{children}</span>

/** The button that sends orders: in LIVE in the colour of LIVE, which nothing else has. */
export function SendButton({ isLive, busy, disabled, children }: { isLive: boolean; busy: boolean; disabled: boolean; children: ReactNode }) {
  return (
    <AppButton type="submit" kind="primary" busy={busy} disabled={disabled} className={isLive ? 'border-info bg-info text-info-foreground hover:bg-info/85' : undefined}>
      {children}
    </AppButton>
  )
}

/** One of a few names as buttons beside each other. */
export function Picker({ label, value, onChange, choices }: { label: string; value: number | undefined; onChange: (id: number) => void; choices: { id: number; name: string }[] }) {
  return (
    <div role="group" aria-label={label} className="flex flex-wrap gap-1.5">
      {choices.map((c) => (
        <AppButton key={c.id} size="small" aria-pressed={c.id === value} className={c.id === value ? 'border-primary bg-primary/10 text-primary dark:bg-primary/10' : undefined} onClick={() => onChange(c.id)}>
          {c.name}
        </AppButton>
      ))}
    </div>
  )
}
