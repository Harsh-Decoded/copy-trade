// What the sections of the Settings page are made of: a title with a line about it at the left, the fields at the
// right, and the buttons that stand at the top of the page.
import { createContext, use, type ReactNode } from 'react'
import { createPortal } from 'react-dom'
import { cn } from '@/lib/utils'

export function SettingsPart({ title, about, side, children }: { title: string; about: ReactNode; side?: ReactNode; children: ReactNode }) {
  return (
    <section aria-label={title} className="grid grid-cols-[250px_minmax(0,1fr)] gap-x-7 gap-y-2 border-b px-[18px] py-4 last:border-b-0">
      <div>
        <h2 className="text-sm font-medium">{title}</h2>
        <div className="pt-0.5 text-2xs text-muted-foreground">{about}</div>
        {side}
      </div>
      <div className="flex min-w-0 flex-col gap-3">{children}</div>
    </section>
  )
}

export const HeadSlot = createContext<HTMLElement | null>(null)

/** The buttons of the open section, shown at the top of the page. */
export function HeadButtons({ children }: { children: ReactNode }) {
  const slot = use(HeadSlot)
  return slot && createPortal(children, slot)
}

export type Fact = { name: string; value: ReactNode }

export function Facts({ items, className }: { items: Fact[]; className?: string }) {
  return (
    <dl className={cn('grid grid-cols-[150px_minmax(0,1fr)] gap-x-4 gap-y-1.5', className)}>
      {items.map(({ name, value }) => (
        <div key={name} className="contents">
          <dt className="text-muted-foreground">{name}</dt>
          <dd className="min-w-0 wrap-anywhere">{value}</dd>
        </div>
      ))}
    </dl>
  )
}

export const Hint = ({ children }: { children: ReactNode }) => <p className="text-2xs text-muted-foreground">{children}</p>
