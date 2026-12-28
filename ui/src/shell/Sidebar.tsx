import type { ReactNode } from 'react'
import { Link } from '@tanstack/react-router'
import { PanelLeftIcon } from 'lucide-react'
import { BrandMark } from '@/components/app/brand'
import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip'
import { brand } from '@/lib/brand'
import { useMe } from '@/lib/engine/live'
import { isBool, usePref } from '@/lib/prefs'
import { cn } from '@/lib/utils'
import { pagesFor, type Page } from './pages'

const ITEM = 'flex min-h-[31px] w-full items-center gap-[9px] rounded-md px-2 [&_svg]:size-4 [&_svg]:shrink-0'

/** With icons only, the name shows next to the icon under the pointer or the focus. */
function Named({ name, narrow, children }: { name: string; narrow: boolean; children: React.ReactElement<Record<string, unknown>> }) {
  if (!narrow) return children
  return (
    <Tooltip>
      <TooltipTrigger render={children} />
      <TooltipContent side="right">{name}</TooltipContent>
    </Tooltip>
  )
}

function Item({ page, narrow }: { page: Page; narrow: boolean }) {
  const Icon = page.icon
  const inside: ReactNode = (
    <>
      <Icon aria-hidden="true" />
      <span className={narrow ? 'sr-only' : undefined}>{page.name}</span>
    </>
  )
  if (!page.path) {
    return (
      <Named name={`${page.name}: not built yet`} narrow={narrow}>
        <span className={cn(ITEM, 'text-muted-foreground')}>
          {inside}
          <span className={narrow ? 'sr-only' : 'ml-auto text-[0.6875rem]'}>Not built yet</span>
        </span>
      </Named>
    )
  }
  return (
    <Named name={page.name} narrow={narrow}>
      <Link
        to={page.path}
        className={ITEM}
        activeOptions={{ exact: true }}
        activeProps={{ className: 'bg-primary font-medium text-primary-foreground' }}
        inactiveProps={{ className: 'hover:bg-accent' }}
      >
        {inside}
      </Link>
    </Named>
  )
}

export function Sidebar() {
  const me = useMe()
  const [narrow, setNarrow] = usePref('sidebar.narrow', false, isBool)
  return (
    <nav aria-label="Pages" className={cn('flex shrink-0 flex-col gap-0.5 overflow-y-auto p-2', narrow ? 'w-12' : 'w-[236px]')}>
      <div className={cn('flex items-center gap-[9px] pt-0.5 pb-1', !narrow && 'px-1')}>
        <BrandMark />
        {!narrow && (
          <span className="grid leading-[17px]">
            <strong className="text-sm leading-[17px] font-medium">{brand.product}</strong>
            <span className="text-2xs leading-[17px] text-muted-foreground">Trade mirroring</span>
          </span>
        )}
      </div>
      {pagesFor(me.may).map(({ group, pages }) => (
        <section key={group} aria-label={group} className="flex flex-col gap-0.5">
          {narrow ? (
            <div className="mx-1 my-2 h-px bg-border" />
          ) : (
            <h2 className="mt-2 px-2 text-2xs leading-6 text-muted-foreground">{group}</h2>
          )}
          {pages.map((page) => (
            <Item key={page.name} page={page} narrow={narrow} />
          ))}
        </section>
      ))}
      <div className="mt-auto">
        <Named name="Show names" narrow={narrow}>
          <button type="button" className={cn(ITEM, 'hover:bg-accent')} onClick={() => setNarrow(!narrow)}>
            <PanelLeftIcon aria-hidden="true" />
            <span className={narrow ? 'sr-only' : undefined}>{narrow ? 'Show names' : 'Show icons only'}</span>
          </button>
        </Named>
      </div>
    </nav>
  )
}
