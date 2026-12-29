// The Settings page. Each section reads and saves its own values, so a part of the app adds one line to SECTIONS and
// one file. The address names the open section, so another page can point at it.
import { useState, type ComponentType } from 'react'
import { useNavigate, useSearch } from '@tanstack/react-router'
import { PageHead, Panel } from '@/components/app/page'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { BackupSection } from './BackupSection'
import { EndOfDaySection } from './EndOfDaySection'
import { MirroringSection } from './MirroringSection'
import { OfficePcsSection } from './OfficePcsSection'
import { HeadSlot } from './parts'
import { ThisPcSection } from './ThisPcSection'

const SECTIONS = [
  { id: 'mirroring', name: 'Mirroring', Section: MirroringSection },
  { id: 'end-of-day', name: 'End of day', Section: EndOfDaySection },
  { id: 'backup', name: 'Backup', Section: BackupSection },
  { id: 'office-pcs', name: 'Office PCs', Section: OfficePcsSection },
  { id: 'this-pc', name: 'This PC and version', Section: ThisPcSection },
] as const satisfies { id: string; name: string; Section: ComponentType }[]

export type SettingsSection = (typeof SECTIONS)[number]['id']
export type SettingsSearch = { section?: SettingsSection }

/** An unknown section opens the first one. */
export const settingsSearch = (search: Record<string, unknown>): SettingsSearch => {
  const section = SECTIONS.find((s) => s.id === search.section)?.id
  return section ? { section } : {}
}

const TAB =
  'h-10 flex-none rounded-none border-0 px-3 font-normal text-muted-foreground data-active:font-medium data-active:text-foreground after:bg-primary group-data-horizontal/tabs:after:bottom-0'

export function SettingsPage() {
  const { section = SECTIONS[0].id } = useSearch({ from: '/settings' })
  const navigate = useNavigate()
  const [slot, setSlot] = useState<HTMLElement | null>(null)
  return (
    <HeadSlot value={slot}>
      <PageHead title="Settings" about="Each change is saved with your name, the value before and the value after.">
        <div ref={setSlot} className="flex flex-wrap gap-2" />
      </PageHead>
      <Panel aria-label="Settings">
        <Tabs
          value={section}
          onValueChange={(next: SettingsSection) => void navigate({ to: '/settings', search: { section: next }, replace: true })}
          className="gap-0"
        >
          <TabsList variant="line" className="w-full justify-start border-b px-3 py-0 group-data-horizontal/tabs:h-10">
            {SECTIONS.map((s) => (
              <TabsTrigger key={s.id} value={s.id} className={TAB}>
                {s.name}
              </TabsTrigger>
            ))}
          </TabsList>
          {SECTIONS.map(({ id, Section }) => (
            <TabsContent key={id} value={id} className="text-xs">
              <Section />
            </TabsContent>
          ))}
        </Tabs>
      </Panel>
    </HeadSlot>
  )
}
