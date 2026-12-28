// Sets up or changes the Market Data log in. It is saved only after a test that worked.
import { useState } from 'react'
import { AboutTest, KeyAnswer, KeyFields, useKeyTest } from '@/components/app/broker-key'
import { AppButton } from '@/components/app/button'
import { AppDialog } from '@/components/app/dialog'
import { Refusal } from '@/components/app/note'
import { useSubmit } from '@/hooks/use-submit'
import { engine } from '@/lib/engine/api'
import { useCanSave } from '@/lib/engine/live'
import type { FeedDraft, FeedView } from '@/lib/engine/types'

export function FeedDialog({ feed, onClose }: { feed: FeedView | null; onClose: () => void }) {
  const canSave = useCanSave()
  // The version the dialog opened with: a change by someone else meanwhile is refused by the engine.
  const [version] = useState(feed?.version ?? null)
  const [values, setValues] = useState({ server: feed?.server ?? '', key: '', secret: '' })
  const draft: FeedDraft = { ...values, version }
  const test = useKeyTest(JSON.stringify(values), () => engine.testMarketData(draft), engine.cancelMarketDataTest)
  const saving = useSubmit()
  const maySave = canSave && !test.busy && test.id !== null
  const save = async () => {
    const id = test.id
    if (id !== null && (await saving.run(() => engine.saveMarketData(draft, id)))) onClose()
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
  return (
    <AppDialog
      title={version === null ? 'Set up Market Data' : 'Change Market Data'}
      about="The Market Data key of XTS. It is another key than the Interactive ones of the clients."
      width={640}
      busy={isBusy}
      onClose={close}
      onSubmit={() => (maySave ? void save() : canSave && startTest())}
      buttons={
        <>
          <AppButton kind="quiet" disabled={isBusy} onClick={close}>
            Cancel
          </AppButton>
          <AppButton kind={maySave ? 'outline' : 'primary'} busy={test.busy} disabled={!canSave || saving.busy} onClick={startTest}>
            {test.answer ? 'Test again' : 'Test'}
          </AppButton>
          <AppButton type="submit" kind={maySave ? 'primary' : 'outline'} busy={saving.busy} disabled={!maySave}>
            Save
          </AppButton>
        </>
      }
    >
      <KeyFields label="Market Data API server" values={values} onChange={setValues} isSaved={version !== null} fields={{ ...test.fields, ...saving.fields }} />
      <KeyAnswer answer={test.answer} works={test.answer?.result === 'works' ? `Market Data log in ${test.answer.user_id}.` : ''} />
      <Refusal error={test.refusal} title="The log in was not tested" />
      <Refusal error={saving.refusal} title="The log in was not saved" />
      <AboutTest />
    </AppDialog>
  )
}
