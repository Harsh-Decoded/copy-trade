import type { ReactNode } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { PanelLeftIcon } from 'lucide-react'
import { BrandMark } from '@/components/app/brand'
import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip'
import { brand } from '@/lib/brand'
import { differencesQuery } from '@/lib/engine/corrections'
import { useMe } from '@/lib/engine/live'
import { count } from '@/lib/format'
import { isBool, usePref } from '@/lib/prefs'
import { cn } from '@/lib/utils'
import { pagesFor, type Page, type PagePath } from './pages'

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

/** A number beside the name of a page, for what waits there. */
type Waiting = { number: number; words: string }

function useWaiting(): Partial<Record<PagePath, Waiting>> {
  const { data: differences } = useQuery(differencesQuery)
  return differences ? { '/positions': { number: differences, words: count(differences, 'difference') } } : {}
}

/** With icons only it lies on the corner of the icon. */
const Badge = ({ waiting, narrow }: { waiting: Waiting; narrow: boolean }) => (
  <span
    className={cn(
      'rounded-full text-center text-2xs',
      narrow ? 'absolute top-0 right-0 min-w-3.5 bg-foreground px-0.5 leading-[14px] text-background' : 'ml-auto min-w-5 bg-current/15 leading-[18px]',
    )}
  >
    <span aria-hidden="true">{waiting.number}</span>
    <span className="sr-only">{waiting.words}</span>
  </span>
)

function Item({ page, narrow, waiting }: { page: Page; narrow: boolean; waiting?: Waiting }) {
  const Icon = page.icon
  const inside: ReactNode = (
    <>
      <Icon aria-hidden="true" />
      <span className={narrow ? 'sr-only' : undefined}>{page.name}</span>
      {waiting && <Badge waiting={waiting} narrow={narrow} />}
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
    <Named name={waiting ? `${page.name}: ${waiting.words}` : page.name} narrow={narrow}>
      <Link
        to={page.path}
        className={cn(ITEM, 'relative')}
        activeOptions={{ exact: true, includeSearch: false }}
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
  const waiting = useWaiting()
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
            <Item key={page.name} page={page} narrow={narrow} waiting={page.path && waiting[page.path]} />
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
