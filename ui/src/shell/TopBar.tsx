import { ChevronDownIcon, CircleCheckIcon, CircleMinusIcon, CircleXIcon, InfoIcon, KeyRoundIcon, LogOutIcon, SunIcon, TriangleAlertIcon } from 'lucide-react'
import { useQuery } from '@tanstack/react-query'
import { ModeBadge, StateBadge } from '@/components/app/badges'
import { KillSwitch } from '@/components/run/KillSwitch'
import { RunButtons } from '@/components/run/RunButtons'
import { RUN } from '@/components/run/words'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { COLOURS } from '@/lib/colours'
import { engine } from '@/lib/engine/api'
import { useCanSave, useDatabase, useMe, useMode } from '@/lib/engine/live'
import { runQuery } from '@/lib/engine/mirroring'
import { accountsQuery, marketDataQuery, mastersQuery } from '@/lib/engine/queries'
import type { Colours } from '@/lib/engine/types'
import { initials, rightWords, xtsLight } from '@/lib/engine/words'
import { toastFailure } from '@/lib/toast'
import { cn } from '@/lib/utils'
import { Bell } from './Bell'
import type { OpenDialog } from './Frame'

const LIGHT = {
  ok: { Icon: CircleCheckIcon, colour: 'text-success' },
  warn: { Icon: TriangleAlertIcon, colour: 'text-warning' },
  bad: { Icon: CircleXIcon, colour: 'text-destructive' },
  none: { Icon: CircleMinusIcon, colour: 'text-muted-foreground' },
}

function Light({ name, state, words }: { name: string; state: keyof typeof LIGHT; words: string }) {
  const { Icon, colour } = LIGHT[state]
  return (
    <span title={`${name}: ${words}`} className="inline-flex items-center gap-1.5 px-[7px] text-2xs whitespace-nowrap">
      <Icon aria-hidden="true" className={cn('size-3.5', colour)} />
      {name}
      <span className="sr-only">: {words}</span>
    </span>
  )
}

function YourMenu({ onOpen }: { onOpen: (dialog: OpenDialog) => void }) {
  const me = useMe()
  const canSave = useCanSave()
  const setColours = (colours: Colours) =>
    void engine.setColours(colours).catch((e: unknown) => toastFailure('The colours were not saved', e))
  return (
    <DropdownMenu>
      <DropdownMenuTrigger
        aria-label={`Your menu, ${me.name}`}
        className="inline-flex min-h-8 items-center gap-2 rounded-md pr-2 pl-1 text-2xs hover:bg-accent aria-expanded:bg-accent"
      >
        <span className="inline-flex size-[26px] items-center justify-center rounded-full bg-sidebar-accent text-[0.6875rem] font-semibold text-primary">
          {initials(me.name)}
        </span>
        <span className="grid text-left leading-[15px]">
          <span className="font-medium">{me.name}</span>
          <span className="text-[0.6875rem] text-muted-foreground">{rightWords(me.right)}</span>
        </span>
        <ChevronDownIcon aria-hidden="true" className="size-3.5" />
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="w-[236px] [&_[role=menuitem]]:min-h-8 [&_[role=menuitem]]:gap-2.5 [&_svg]:size-4">
        <DropdownMenuSub>
          <DropdownMenuSubTrigger disabled={!canSave} className="[&>svg:last-child]:ml-0">
            <SunIcon />
            Colours
            <span className="ml-auto text-muted-foreground">{COLOURS.find((c) => c.value === me.colours)?.words}</span>
          </DropdownMenuSubTrigger>
          <DropdownMenuSubContent className="w-44">
            <DropdownMenuRadioGroup value={me.colours} onValueChange={(v) => setColours(v as Colours)}>
              {COLOURS.map((c) => (
                <DropdownMenuRadioItem key={c.value} value={c.value} closeOnClick>
                  {c.words}
                </DropdownMenuRadioItem>
              ))}
            </DropdownMenuRadioGroup>
          </DropdownMenuSubContent>
        </DropdownMenuSub>
        <DropdownMenuItem disabled={!canSave} onClick={() => onOpen('password')}>
          <KeyRoundIcon />
          Change your password
        </DropdownMenuItem>
        <DropdownMenuItem onClick={() => onOpen('about')}>
          <InfoIcon />
          About this version
        </DropdownMenuItem>
        <DropdownMenuSeparator />
        <DropdownMenuItem onClick={() => void engine.logOut()}>
          <LogOutIcon />
          Log out
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

export function TopBar({ onOpen }: { onOpen: (dialog: OpenDialog) => void }) {
  const database = useDatabase()
  const up = database?.state === 'up'
  const master = useQuery(mastersQuery).data
  const mode = useMode()
  const run = useQuery(runQuery).data?.run
  const xts = xtsLight(useQuery(accountsQuery).data, useQuery(marketDataQuery).data)
  return (
    <header className={cn('flex min-h-11 flex-wrap items-center gap-x-2.5 gap-y-1.5 pr-2.5 pl-1', mode === 'live' && 'mr-2 mb-1.5 rounded-b-lg border border-t-0 border-destructive bg-destructive/14 pl-3')}>
      <span className="text-2xs text-muted-foreground">{master?.title ?? 'No master set yet'}</span>
      <div className="ml-auto flex flex-wrap items-center gap-x-2 gap-y-1">
        {run && <StateBadge tone={RUN[run].tone}>Mirroring is {RUN[run].words.toLowerCase()}</StateBadge>}
        <RunButtons run={run} size="small" only={['pause', 'resume']} />
        <KillSwitch />
        <span className="h-5 w-px bg-border" />
        <Light name="Master" state={master?.light.light ?? 'none'} words={master?.light.words ?? 'not known'} />
        <Light name="XTS" state={xts.light} words={xts.words} />
        <Light name="Database" state={up ? 'ok' : 'bad'} words={up ? 'up' : 'stopped'} />
        <ModeBadge mode={mode} />
        <Bell />
        <span className="h-5 w-px bg-border" />
        <YourMenu onOpen={onOpen} />
      </div>
    </header>
  )
}
