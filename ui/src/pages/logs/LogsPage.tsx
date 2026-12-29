import { useState } from 'react'
import { useNavigate, useSearch } from '@tanstack/react-router'
import { useInfiniteQuery } from '@tanstack/react-query'
import { markTone, StateBadge } from '@/components/app/badges'
import { PageHead, Panel } from '@/components/app/page'
import { dayOf, type PickedDay } from '@/components/app/pickers'
import { DownloadButton } from '@/components/downloads/DownloadButton'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { useToday } from '@/hooks/use-today'
import { problemsQuery } from '@/lib/engine/mirroring'
import { ActionsTab } from './ActionsTab'
import { AppLogTab } from './AppLogTab'
import { ProblemsTab } from './ProblemsTab'

const TAB =
  'h-10 flex-none rounded-none border-0 px-3 font-normal text-muted-foreground data-active:font-medium data-active:text-foreground after:bg-primary group-data-horizontal/tabs:after:bottom-0'

const TABS = [
  { id: 'problems', name: 'Problems' },
  { id: 'actions', name: 'Actions' },
  { id: 'app-log', name: 'App log' },
] as const

type TabId = (typeof TABS)[number]['id']

/** The address names the open tab, so that the bell can point at the problems. An unknown one opens the first. */
export const logsSearch = (search: Record<string, unknown>): { tab?: TabId } => {
  const tab = TABS.find((t) => t.id === search.tab)?.id
  return tab ? { tab } : {}
}

export function LogsPage() {
  const { tab = 'problems' } = useSearch({ from: '/logs' })
  const navigate = useNavigate()
  const today = useToday()
  const [day, setDay] = useState<PickedDay>('today')
  const problems = useInfiniteQuery(problemsQuery(true)).data?.pages[0]
  return (
    <>
      <PageHead title="Logs and actions" about="What went wrong, what everyone did, and the app’s own log. Times are IST.">
        <DownloadButton ticked={['actions']} day={(tab === 'actions' && dayOf(day, today)) || today} />
      </PageHead>
      <Panel aria-label="Logs and actions">
        <Tabs value={tab} onValueChange={(next: TabId) => void navigate({ to: '/logs', search: { tab: next }, replace: true })} className="gap-0">
          <TabsList variant="line" className="w-full justify-start border-b px-3 py-0 group-data-horizontal/tabs:h-10">
            {TABS.map(({ id, name }) => (
              <TabsTrigger key={id} value={id} className={TAB}>
                {name}
                {id === 'problems' && !!problems?.open && <StateBadge tone={markTone({ light: problems.light, words: '' })}>{problems.open}</StateBadge>}
              </TabsTrigger>
            ))}
          </TabsList>
          <TabsContent value="problems" className="text-xs">
            <ProblemsTab />
          </TabsContent>
          <TabsContent value="actions" className="text-xs">
            <ActionsTab day={day} onDay={setDay} />
          </TabsContent>
          <TabsContent value="app-log" className="text-xs">
            <AppLogTab />
          </TabsContent>
        </Tabs>
      </Panel>
    </>
  )
}
