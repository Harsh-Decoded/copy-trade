// The app's buttons over the stock one: 32 px high, 28 px inside tables and cards, 40 px across a log in form.
import type { ComponentProps } from 'react'
import { Button } from '@/components/ui/button'
import { Spinner } from '@/components/ui/spinner'
import { cn } from '@/lib/utils'

type Kind = 'primary' | 'outline' | 'quiet' | 'danger'
type Size = 'normal' | 'small' | 'form'

const VARIANT = { primary: 'default', outline: 'outline', quiet: 'ghost', danger: 'outline' } as const
const KIND: Record<Kind, string> = {
  primary: 'border-primary',
  outline: 'border-input bg-card dark:bg-card hover:bg-accent dark:hover:bg-accent',
  quiet: '',
  danger: 'border-destructive bg-transparent text-destructive hover:bg-destructive/10 hover:text-destructive dark:bg-transparent dark:hover:bg-destructive/10',
}
const SIZE: Record<Size, string> = {
  normal: 'h-8 gap-[7px] px-3',
  small: 'h-7 gap-1.5 px-3',
  form: 'h-10 w-full text-sm',
}

type Props = Omit<ComponentProps<typeof Button>, 'variant' | 'size'> & { kind?: Kind; size?: Size; busy?: boolean }

export function AppButton({ kind = 'outline', size = 'normal', busy = false, disabled, className, children, ...props }: Props) {
  return (
    <Button
      variant={VARIANT[kind]}
      disabled={disabled || busy}
      className={cn(KIND[kind], SIZE[size], "[&_svg:not([class*='size-'])]:size-[15px]", className)}
      {...props}
    >
      {busy && <Spinner />}
      {children}
    </Button>
  )
}
