// The bell on every page: how many problems are open, and the newest of them.
import { useState } from 'react'
import { useInfiniteQuery } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { BellIcon, CircleXIcon, TriangleAlertIcon } from 'lucide-react'
import { AppButton } from '@/components/app/button'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import { useToday } from '@/hooks/use-today'
import { problemsQuery } from '@/lib/engine/mirroring'
import { count, fmtWhen } from '@/lib/format'
import { cn } from '@/lib/utils'

/** The others are one press away. */
const SHOWN = 5

export function Bell() {
  const today = useToday()
  const [open, setOpen] = useState(false)
  const problems = useInfiniteQuery(problemsQuery(true)).data?.pages[0]
  const number = problems?.open ?? 0
  const title = number === 0 ? 'No open problems' : count(number, 'open problem')
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger render={<button type="button" aria-label={title} title={title} className="relative inline-flex size-8 items-center justify-center rounded-md hover:bg-accent aria-expanded:bg-accent" />}>
        <BellIcon aria-hidden="true" className="size-4" />
        {number > 0 && (
          <span
            aria-hidden="true"
            className={cn(
              'absolute -top-0.5 -right-0.5 inline-flex h-4 min-w-4 items-center justify-center rounded-full px-1 text-[0.625rem] font-semibold text-background',
              problems?.light === 'bad' ? 'bg-destructive' : 'bg-warning',
            )}
          >
            {number > 99 ? '99+' : number}
          </span>
        )}
      </PopoverTrigger>
      <PopoverContent align="end" className="w-[400px] gap-0 p-0" aria-label="Open problems">
        <h2 className="px-3.5 py-2.5 text-sm font-medium">{title}</h2>
        <ul>
          {problems?.rows.slice(0, SHOWN).map((p) => {
            const Icon = p.mark.light === 'bad' ? CircleXIcon : TriangleAlertIcon
            return (
              <li key={p.id} className="flex gap-2.5 border-t px-3.5 py-2">
                <Icon role="img" aria-label={p.mark.light === 'bad' ? 'Red' : 'Yellow'} className={cn('mt-0.5 size-[17px] shrink-0', p.mark.light === 'bad' ? 'text-destructive' : 'text-warning')} />
                <div className="min-w-0">
                  {p.title}
                  <div className="text-2xs text-muted-foreground">
                    {fmtWhen(p.at, today)}, {p.mark.words}
                  </div>
                </div>
              </li>
            )
          })}
        </ul>
        <div className="flex justify-end border-t px-3.5 py-2.5">
          <AppButton size="small" nativeButton={false} render={<Link to="/logs" search={{ tab: 'problems' }} />} onClick={() => setOpen(false)}>
            All problems
          </AppButton>
        </div>
      </PopoverContent>
    </Popover>
  )
}
