// Numbers in tables: one width for every digit, and a colour besides the sign.
import type { ReactNode } from 'react'
import { signed } from '@/lib/format'
import { cn } from '@/lib/utils'

export function Num({ children, className }: { children: ReactNode; className?: string }) {
  return <span className={cn('font-mono text-[0.78125rem] whitespace-nowrap tabular-nums', className)}>{children}</span>
}

export function Signed({ n, className }: { n: number; className?: string }) {
  const colour = n > 0 ? 'text-success' : n < 0 ? 'text-destructive' : 'text-muted-foreground'
  return <Num className={cn(colour, className)}>{signed(n)}</Num>
}

export const Units = ({ n }: { n: number }) => <Num>{n.toLocaleString('en-IN')}</Num>
