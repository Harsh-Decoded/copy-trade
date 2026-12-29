// The masters at the top of the page; the pressed one is shown below.
import { StateBadge, markTone } from '@/components/app/badges'
import type { MasterView } from '@/lib/engine/types'
import { count } from '@/lib/format'
import { cn } from '@/lib/utils'

function codesOf(master: MasterView): string {
  if (master.account) return `XTS account ${master.account.account}`
  return [...new Set(master.sources.map((s) => s.account))].join(', ') || 'No files yet'
}

export function MasterList({ masters, clientsOf, chosen, onChoose }: { masters: MasterView[]; clientsOf: (id: number) => number; chosen: number; onChoose: (id: number) => void }) {
  return (
    <div role="group" aria-label="Masters" className="grid grid-cols-[repeat(auto-fill,minmax(230px,1fr))] gap-2">
      {masters.map((master) => (
        <button
          key={master.id}
          type="button"
          aria-pressed={master.id === chosen}
          onClick={() => onChoose(master.id)}
          className={cn(
            'flex flex-col gap-1 rounded-lg border bg-card px-3.5 py-2.5 text-left outline-none hover:bg-muted/50 focus-visible:ring-2 focus-visible:ring-ring',
            master.id === chosen && 'border-primary ring-1 ring-primary',
          )}
        >
          <span className="flex items-center justify-between gap-2">
            <strong className="truncate text-sm font-medium" title={master.name}>
              {master.name}
            </strong>
            <StateBadge tone={markTone(master.light)}>{master.light.words}</StateBadge>
          </span>
          <span className="truncate text-2xs text-muted-foreground">
            {codesOf(master)} · {count(clientsOf(master.id), 'client')}
          </span>
        </button>
      ))}
    </div>
  )
}
