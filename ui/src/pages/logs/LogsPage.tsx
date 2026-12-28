import { PageHead, Panel } from '@/components/app/page'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { ActionsTab } from './ActionsTab'
import { AppLogTab } from './AppLogTab'

const TAB =
  'h-10 flex-none rounded-none border-0 px-3 font-normal text-muted-foreground data-active:font-medium data-active:text-foreground after:bg-primary group-data-horizontal/tabs:after:bottom-0'

export function LogsPage() {
  return (
    <>
      <PageHead
        title="Logs and actions"
        about="Every button press with the person and the time, and the app’s own log. Times are IST."
      />
      <Panel aria-label="Logs and actions">
        <Tabs defaultValue="actions" className="gap-0">
          <TabsList variant="line" className="w-full justify-start border-b px-3 py-0 group-data-horizontal/tabs:h-10">
            <TabsTrigger value="actions" className={TAB}>
              Actions
            </TabsTrigger>
            <TabsTrigger value="app-log" className={TAB}>
              App log
            </TabsTrigger>
          </TabsList>
          <TabsContent value="actions" className="text-xs">
            <ActionsTab />
          </TabsContent>
          <TabsContent value="app-log" className="text-xs">
            <AppLogTab />
          </TabsContent>
        </Tabs>
      </Panel>
    </>
  )
}
