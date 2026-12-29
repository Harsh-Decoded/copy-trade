// Start, Pause, Resume and Stop. Each press is confirmed, because it changes what every client gets.
import { useState, type ReactNode } from 'react'
import { PauseIcon, PlayIcon, SquareIcon } from 'lucide-react'
import { AppButton } from '@/components/app/button'
import { AskDialog } from '@/components/app/dialog'
import { useCanSave, useMe } from '@/lib/engine/live'
import { mirroring } from '@/lib/engine/mirroring'
import type { Run } from '@/lib/engine/types'
import { StartDialog } from './StartDialog'

type Press = 'start' | 'pause' | 'resume' | 'stop'

const BUTTON = {
  start: { words: 'Start', Icon: PlayIcon, kind: 'primary' },
  pause: { words: 'Pause', Icon: PauseIcon, kind: 'outline' },
  resume: { words: 'Resume', Icon: PlayIcon, kind: 'primary' },
  stop: { words: 'Stop', Icon: SquareIcon, kind: 'outline' },
} as const satisfies Record<Press, unknown>

const PRESSES: Record<Run, Press[]> = { stopped: ['start'], running: ['pause', 'stop'], paused: ['resume', 'stop'] }

const List = ({ children }: { children: ReactNode }) => <ul className="flex list-disc flex-col gap-1 pl-5">{children}</ul>

function Question({ press, onClose }: { press: Press; onClose: () => void }) {
  switch (press) {
    case 'start':
      return <StartDialog onClose={onClose} />
    case 'pause':
      return (
        <AskDialog title="Pause mirroring?" about="For all clients, until someone presses Resume." action="Pause now" kind="primary" width={520} onAction={mirroring.pause} onClose={onClose}>
          <List>
            <li>Nothing more is sent, exits included.</li>
            <li>The trades of the masters are still read and counted.</li>
            <li>What a master opens meanwhile is not bought later: the client waits until the master is flat.</li>
            <li>What a master closes meanwhile stays open at the client and is shown as a problem.</li>
          </List>
        </AskDialog>
      )
    case 'resume':
      return (
        <AskDialog title="Resume mirroring?" about="For all clients, from now on." action="Resume now" kind="primary" width={520} onAction={mirroring.resume} onClose={onClose}>
          <List>
            <li>The next trades of the masters are mirrored again.</li>
            <li>What was missed during the pause is not sent later. It stands in the list of problems.</li>
          </List>
        </AskDialog>
      )
    case 'stop':
      return (
        <AskDialog title="Stop mirroring?" about="For all clients, until someone presses Start." action="Stop now" width={520} onAction={mirroring.stop} onClose={onClose}>
          <List>
            <li>Nothing more is sent, exits included. Positions of the clients stay as they are.</li>
            <li>The trades of the masters are still read and counted, not mirrored.</li>
            <li>Before the next start everything is looked at again.</li>
          </List>
        </AskDialog>
      )
  }
}

/** Only for a person who may press them. `only` leaves the others out, for the header. */
export function RunButtons({ run, size, only }: { run: Run | undefined; size?: 'small'; only?: Press[] }) {
  const canSave = useCanSave()
  const may = useMe().may.includes('daily_work')
  const [press, setPress] = useState<Press | null>(null)
  if (!run || !may) return null
  const shown = PRESSES[run].filter((one) => !only || only.includes(one))
  return (
    <>
      {shown.map((one) => {
        const { words, Icon, kind } = BUTTON[one]
        return (
          <AppButton key={one} size={size} kind={kind} disabled={!canSave} onClick={() => setPress(one)}>
            <Icon />
            {words}
          </AppButton>
        )
      })}
      {press && <Question press={press} onClose={() => setPress(null)} />}
    </>
  )
}
