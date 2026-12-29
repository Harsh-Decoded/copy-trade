// Lets one more office PC in (part 10, rules 9 and 10): its name first, then the code, which is shown once. The dialog
// sees by itself that the PC has come.
import { useState } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { AppButton } from '@/components/app/button'
import { AppDialog } from '@/components/app/dialog'
import { TextField } from '@/components/app/fields'
import { Banner, Refusal } from '@/components/app/note'
import { useNow } from '@/hooks/use-now'
import { useSubmit } from '@/hooks/use-submit'
import { office, officeQuery, type NewCode, type OfficeView } from '@/lib/engine/office'
import { addressesOf, codeWords } from './office'
import { Facts } from './parts'

export function AddPcDialog({ view, onClose }: { view: OfficeView; onClose: () => void }) {
  const [made, setMade] = useState<{ code: NewCode; name: string; known: number[] } | null>(null)
  if (!made) return <NameDialog open={view.code?.name} onMade={(code, name) => setMade({ code, name, known: view.pcs.map((pc) => pc.id) })} onClose={onClose} />
  const come = view.pcs.find((pc) => !made.known.includes(pc.id))
  return <CodeDialog view={view} code={made.code} name={come?.name ?? made.name} hasCome={come !== undefined} onAgain={() => setMade(null)} onClose={onClose} />
}

function NameDialog({ open, onMade, onClose }: { open?: string; onMade: (code: NewCode, name: string) => void; onClose: () => void }) {
  const queries = useQueryClient()
  const [name, setName] = useState('')
  const { busy, refusal, fields, run } = useSubmit()
  const make = () =>
    void run(async () => {
      const code = await office.add(name)
      // First what the main PC says of it: the next dialog watches whether the code is still open.
      await queries.invalidateQueries({ queryKey: officeQuery.queryKey })
      onMade(code, name.trim())
    })
  return (
    <AppDialog
      title="Add an office PC"
      about="Its name stands in the record of every action that is done there."
      busy={busy}
      onClose={onClose}
      onSubmit={() => name.trim() !== '' && make()}
      buttons={
        <>
          <AppButton kind="quiet" disabled={busy} onClick={onClose}>
            Cancel
          </AppButton>
          <AppButton type="submit" kind="primary" busy={busy} disabled={name.trim() === ''}>
            Make a code
          </AppButton>
        </>
      }
    >
      <TextField label="Name of the PC" value={name} onChange={setName} hint="Such as Dealing desk 2" error={fields.name} maxLength={40} autoFocus />
      {open && <p className="text-warning">The open code for {open} is void as soon as you make a new one.</p>}
      <Refusal error={refusal} title="No code was made" />
    </AppDialog>
  )
}

function CodeDialog({
  view,
  code,
  name,
  hasCome,
  onAgain,
  onClose,
}: {
  view: OfficeView
  code: NewCode
  name: string
  hasCome: boolean
  onAgain: () => void
  onClose: () => void
}) {
  const now = useNow(1000)
  const words = codeWords(code.until, now)
  // Also before its time: 5 wrong tries, or somebody cancelled it or made another one.
  const isGone = !words || view.code?.until !== code.until
  const places = addressesOf([...(view.pc_name ? [view.pc_name] : []), ...view.addresses], view.port)
  return (
    <AppDialog
      title={hasCome ? `${name} is connected` : `The code for ${name}`}
      about={hasCome ? 'Whoever sits there can log in now, with their own user.' : 'It is shown only here and only now.'}
      width={520}
      onClose={onClose}
      buttons={
        <>
          {isGone && !hasCome && <AppButton onClick={onAgain}>Make a new code</AppButton>}
          <AppButton kind="primary" onClick={onClose}>
            {hasCome ? 'Done' : 'Close'}
          </AppButton>
        </>
      }
    >
      {hasCome ? (
        <Banner tone="ok" title="The code is used">
          It lets no other PC in.
        </Banner>
      ) : isGone ? (
        <Banner tone="warning" title="This code is void">
          Its 10 minutes are over, it was typed wrong 5 times, or somebody cancelled it or made another one.
        </Banner>
      ) : (
        <>
          <p aria-label="Connection code" className="rounded-lg border border-primary bg-primary/10 px-4 py-3 text-center font-mono text-lg font-semibold tracking-wide select-all">
            {code.code}
          </p>
          <p role="timer" className="text-center text-muted-foreground">
            {words}
          </p>
          <ol className="list-decimal space-y-1 pl-5">
            <li>On the other PC, install the app with the same setup file and open it.</li>
            <li>On its first page press “This is an office PC”.</li>
            <li>Type the main PC and the code.</li>
          </ol>
          <Facts items={[{ name: 'Main PC', value: <span className="font-mono">{places.join(' or ') || 'It is in no office network now'}</span> }]} />
        </>
      )}
    </AppDialog>
  )
}
