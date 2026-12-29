// Numbers in tables: one width for every digit, and a colour besides the sign.
import type { ReactNode } from 'react'
import { signed, signedMoney, signedRupees } from '@/lib/format'
import { cn } from '@/lib/utils'

export function Num({ children, className }: { children: ReactNode; className?: string }) {
  return <span className={cn('font-mono text-[0.78125rem] whitespace-nowrap tabular-nums', className)}>{children}</span>
}

export function Signed({ n, className }: { n: number; className?: string }) {
  const colour = n > 0 ? 'text-success' : n < 0 ? 'text-destructive' : 'text-muted-foreground'
  return <Num className={cn(colour, className)}>{signed(n)}</Num>
}

export const Units = ({ n }: { n: number }) => <Num>{n.toLocaleString('en-IN')}</Num>

/** A result to the paisa, in a table whose head says rupees. */
export const Money = ({ exact }: { exact: string }) => <Result words={signedMoney(exact)} />

/** A result in whole rupees; `not known` while a part of it is missing. */
export function Rupees({ exact, className }: { exact: string | null; className?: string }) {
  if (exact === null) return <span className="whitespace-nowrap text-muted-foreground">not known</span>
  return <Result words={signedRupees(exact)} className={className} />
}

function Result({ words, className }: { words: string; className?: string }) {
  const colour = words.startsWith('+') ? 'text-success' : words.startsWith('−') ? 'text-destructive' : 'text-muted-foreground'
  return <Num className={cn(colour, className)}>{words}</Num>
}
