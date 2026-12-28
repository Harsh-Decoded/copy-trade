// The parts every page is made of: its heading (with the red note while the database is away), a card with a title, and what a card shows while its values load, when
// they could not be read, and when there are none.
import type { ReactNode } from 'react'
import { Skeleton } from '@/components/ui/skeleton'
import { brand } from '@/lib/brand'
import { useDatabase } from '@/lib/engine/live'
import { fmtClock } from '@/lib/format'
import { cn } from '@/lib/utils'
import { Note } from './note'

/** On every page while the database is away. */
function DatabaseStopped() {
  const database = useDatabase()
  if (database?.state !== 'down') return null
  return (
    <Note tone="bad" title={`The database stopped at ${fmtClock(database.since)}`}>
      {brand.product} starts it again by itself. Until then nothing can be saved, so the buttons are switched off and nothing is
      mirrored.
    </Note>
  )
}

export function PageHead({ title, about, children }: { title: string; about: string; children?: ReactNode }) {
  return (
    <>
      <div className="flex flex-wrap items-start justify-between gap-2.5">
        <div>
          <h1 className="text-[1.1875rem] leading-[25px] font-semibold">{title}</h1>
          <p className="mt-0.5 text-muted-foreground">{about}</p>
        </div>
        <div className="flex flex-wrap gap-2">{children}</div>
      </div>
      <DatabaseStopped />
    </>
  )
}

/** It never shrinks: the page scrolls, and no row is cut off. */
export function Panel({ children, className, ...props }: { children: ReactNode; className?: string; 'aria-label'?: string }) {
  return (
    <section className={cn('min-w-0 shrink-0 overflow-hidden rounded-lg border bg-card', className)} {...props}>
      {children}
    </section>
  )
}

export function TitledPanel({ title, about, end, children }: { title: string; about: string; end?: ReactNode; children: ReactNode }) {
  return (
    <Panel aria-label={title}>
      <div className="flex flex-wrap items-center justify-between gap-2 px-4 py-3">
        <div>
          <h2 className="text-sm font-medium">{title}</h2>
          <div className="text-2xs text-muted-foreground">{about}</div>
        </div>
        {end}
      </div>
      {children}
    </Panel>
  )
}

export function Loading({ rows = 5 }: { rows?: number }) {
  return (
    <div role="status" aria-label="Loading" className="flex flex-col gap-2 border-t p-4">
      {Array.from({ length: rows }, (_, i) => (
        <Skeleton key={i} className="h-5" />
      ))}
    </div>
  )
}

export function Nothing({ children }: { children: ReactNode }) {
  return <p className="border-t px-4 py-8 text-center text-muted-foreground">{children}</p>
}
