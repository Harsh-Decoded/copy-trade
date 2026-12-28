// Adds or changes an XTS log in. What goes to the broker is saved only after a test that worked; another name alone needs
// no test.
import { useState } from 'react'
import { AboutTest, KeyAnswer, KeyFields, useKeyTest } from '@/components/app/broker-key'
import { AppButton } from '@/components/app/button'
import { AppDialog, AskDialog } from '@/components/app/dialog'
import { TextField } from '@/components/app/fields'
import { Refusal } from '@/components/app/note'
import { useSubmit } from '@/hooks/use-submit'
import { engine } from '@/lib/engine/api'
import { useCanSave } from '@/lib/engine/live'
import type { LogInDraft, LogInTest, LogInView } from '@/lib/engine/types'
import { kindWords } from './words'

const USUAL_VERSION = 'interactive_1.0.1'

const worksWords = (test: LogInTest | null): string => {
  if (test?.result !== 'works') return ''
  const kind = test.kind === 'dealer' ? 'Dealer log in' : 'Log in of one client,'
  const clients = test.kind === 'dealer' && test.codes > 0 ? ` with ${kindWords(test).replace('Dealer, ', '')}` : ''
  return `${kind} ${test.user_id}${clients}. Allowed: ${test.allowed}.`
}

export function LogInDialog({ logIn, onClose }: { logIn?: LogInView; onClose: () => void }) {
  const canSave = useCanSave()
  // The values the dialog opened with: a change by someone else meanwhile is refused by the engine, never written over.
  const [seen] = useState(logIn)
  const [name, setName] = useState(seen?.name ?? '')
  const [version, setVersion] = useState(seen ? seen.api_version : USUAL_VERSION)
  const [values, setValues] = useState({ server: seen?.server ?? '', key: '', secret: '' })
  const [isDeleting, setIsDeleting] = useState(false)
  const draft: LogInDraft = { id: seen?.id ?? null, name, api_version: version, ...values, version: seen?.version ?? null }
  const test = useKeyTest(JSON.stringify([version, values]), () => engine.testLogIn(draft), engine.cancelLogInTest)
  const saving = useSubmit()

  const isSameKey = !!seen && values.key === '' && values.secret === '' && values.server === seen.server && version === seen.api_version
  const maySave = canSave && !test.busy && (test.id !== null || (isSameKey && name !== seen.name))
  const save = async () => {
    if (await saving.run(() => engine.saveLogIn(draft, test.id))) onClose()
  }
  const startTest = () => {
    saving.clear()
    void test.start()
  }
  const close = () => {
    test.end()
    onClose()
  }
  const isBusy = test.busy || saving.busy
  const fields = { ...test.fields, ...saving.fields }

  if (seen && isDeleting) {
    return (
      <AskDialog
        title={`Delete the log in ${seen.name}?`}
        about="The app logs it out and forgets its key. Nothing else changes at the broker, and all earlier records stay."
        action="Delete the log in"
        onAction={async () => {
          await engine.deleteLogIn(seen.id, seen.version)
          onClose()
        }}
        onClose={() => setIsDeleting(false)}
      />
    )
  }
  const testKind = maySave ? 'outline' : 'primary'
  return (
    <AppDialog
      title={seen ? `Change the log in ${seen.name}` : 'Add an XTS log in'}
      about="Use a key that no other program uses."
      width={640}
      busy={isBusy}
      onClose={close}
      onSubmit={() => (maySave ? void save() : canSave && startTest())}
      buttons={
        <>
          {seen && (
            <AppButton
              kind="danger"
              className="mr-auto"
              disabled={!canSave || isBusy || seen.clients_here > 0}
              title={seen.clients_here > 0 ? 'Clients use this log in. Move or delete them first' : undefined}
              onClick={() => {
                test.end()
                setIsDeleting(true)
              }}
            >
              Delete
            </AppButton>
          )}
          <AppButton kind="quiet" disabled={isBusy} onClick={close}>
            Cancel
          </AppButton>
          <AppButton kind={testKind} busy={test.busy} disabled={!canSave || saving.busy} onClick={startTest}>
            {test.answer ? 'Test again' : 'Test'}
          </AppButton>
          <AppButton type="submit" kind={maySave ? 'primary' : 'outline'} busy={saving.busy} disabled={!maySave}>
            Save
          </AppButton>
        </>
      }
    >
      <div className="grid grid-cols-2 items-start gap-3">
        <TextField label="Name" value={name} onChange={setName} hint="Your own name for this log in" error={fields.name} autoFocus />
        <TextField label="API version" value={version} onChange={setVersion} hint="As your broker names it. Empty sends none" error={fields.api_version} />
      </div>
      <KeyFields label="Interactive API server" values={values} onChange={setValues} isSaved={!!seen} fields={fields} />
      <KeyAnswer answer={test.answer} works={worksWords(test.answer)} />
      <Refusal error={test.refusal} title="The log in was not tested" />
      <Refusal error={saving.refusal} title="The log in was not saved" />
      <AboutTest />
    </AppDialog>
  )
}
