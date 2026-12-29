// Makes this PC an office PC, with a code that an admin reads on the main PC (part 10).
import { useState } from 'react'
import { AppButton } from '@/components/app/button'
import { TextField } from '@/components/app/fields'
import { Refusal } from '@/components/app/note'
import { useSubmit } from '@/hooks/use-submit'
import { office } from '@/lib/engine/office'
import { EntryPage } from './EntryPage'

export function ConnectPage({ first = '', back, onBack }: { first?: string; back: string; onBack: () => void }) {
  const [address, setAddress] = useState(first)
  const [code, setCode] = useState('')
  const { busy, refusal, fields, run } = useSubmit()
  const ready = address.trim() !== '' && code.trim() !== ''
  return (
    <EntryPage
      title="Connect to the main PC"
      about="The app runs on the main PC. This PC shows it, with the same users, passwords and rights."
      onSubmit={() => ready && void run(() => office.connect({ address, code }))}
    >
      <ol className="list-decimal rounded-lg border bg-muted py-3 pr-3.5 pl-8">
        <li>An admin opens Settings, Office PCs on the main PC.</li>
        <li>There the admin presses “Add an office PC” and reads the name and the code to you.</li>
      </ol>
      <TextField
        label="Main PC"
        value={address}
        onChange={setAddress}
        hint="Its name or its address, such as MAIN-PC or 192.168.1.10"
        error={fields.address}
        disabled={busy}
        autoFocus={first === ''}
      />
      <TextField
        label="Connection code"
        value={code}
        onChange={setCode}
        hint="6 groups of 4 letters and digits. Good for one PC and 10 minutes"
        error={fields.code}
        disabled={busy}
        autoFocus={first !== ''}
        className="h-full px-2.5 font-mono text-xs uppercase md:text-xs"
      />
      <Refusal error={refusal} title="This PC is not connected" />
      <div className="grid gap-2">
        <AppButton type="submit" kind="primary" size="form" busy={busy} disabled={!ready}>
          Connect this PC
        </AppButton>
        <AppButton kind="quiet" disabled={busy} onClick={onBack}>
          {back}
        </AppButton>
      </div>
    </EntryPage>
  )
}
