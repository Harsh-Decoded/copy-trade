// A trade file was written again and says something else: a person looks at the dealer software and decides (rule 14).
import { useState } from 'react'
import { AppButton } from '@/components/app/button'
import { AppDialog } from '@/components/app/dialog'
import { ChoiceCards } from '@/components/app/fields'
import { Banner, Refusal } from '@/components/app/note'
import { Panel } from '@/components/app/page'
import { DataTable, type Column } from '@/components/app/table'
import { useSubmit } from '@/hooks/use-submit'
import { engine } from '@/lib/engine/api'
import { useCanSave } from '@/lib/engine/live'
import type { Decision, WrittenAgain } from '@/lib/engine/types'
import { count, fmtClock } from '@/lib/format'
import { Signed } from '@/components/app/numbers'
import { useChosenMaster } from './chosen'
import { holdsWords, kindWords } from './words'

type Difference = WrittenAgain['differences'][number]

/** `again` is always the newest comparison; its number goes with the decision, so the engine refuses an older one. */
export function CompareDialog({ again, onClose }: { again: WrittenAgain; onClose: () => void }) {
  const chosen = useChosenMaster()
  const [choice, setChoice] = useState<Decision['choice']>('new_file')
  const { busy, refusal, run } = useSubmit()
  const canSave = useCanSave()
  const { kind, segment, day, id, differences } = again
  const decide = async () => {
    if (await run(() => engine.decideWrittenAgain(chosen, { kind, segment, day, id, choice }))) onClose()
  }
  const columns: Column<Difference>[] = [
    { id: 'contract', head: 'Contract', cell: (d) => <strong className="font-medium">{d.contract}</strong> },
    { id: 'file', head: `${kindWords(kind)} file`, cell: () => again.name },
    { id: 'before', head: 'Counted before', right: true, cell: (d) => <Signed n={d.before} /> },
    { id: 'now', head: 'In the new file', right: true, cell: (d) => <Signed n={d.now} /> },
    { id: 'difference', head: 'Difference', right: true, cell: (d) => <Signed n={d.now - d.before} /> },
  ]
  const same = again.contracts - differences.length
  return (
    <AppDialog
      title="The file was written again"
      about={`${kindWords(kind)} files, ${again.name}, ${fmtClock(again.since)}. Before: ${count(again.trades_before, 'trade')} of ${again.account}. Now: ${again.trades_now.toLocaleString('en-IN')}.`}
      width={640}
      busy={busy}
      onClose={onClose}
      buttons={
        <>
          <AppButton kind="quiet" disabled={busy} onClick={onClose}>
            Decide later
          </AppButton>
          <AppButton kind="primary" busy={busy} disabled={!canSave} onClick={() => void decide()}>
            Use this
          </AppButton>
        </>
      }
    >
      <Refusal error={refusal} title="Nothing was decided" />
      <Banner tone="warning" title={`${same} of ${count(again.contracts, 'contract')} ${same === 1 ? 'is' : 'are'} the same`}>
        {differences.length === 1 ? 'One is' : `${differences.length} are`} different. The dealer software may have left out a trade, or taken one back.
      </Banner>
      <Panel aria-label="Differences">
        <div className="max-h-60 overflow-y-auto">
          <DataTable label="Differences" columns={columns} rows={differences} rowKey={(d) => d.contract} minWidth={560} />
        </div>
      </Panel>
      <ChoiceCards
        legend="Which count is right?"
        value={choice}
        onChange={setChoice}
        disabled={busy}
        choices={[
          { value: 'new_file', words: 'The new file is right', about: `${holdsWords(differences, 'now')}. Reading goes on from there` },
          { value: 'earlier_count', words: 'The earlier count is right', about: `${holdsWords(differences, 'before')}. Only newer trades of the new file are added` },
        ]}
      />
      <p className="text-2xs text-muted-foreground">Check the dealer software first. Your choice is written to the record of actions.</p>
    </AppDialog>
  )
}
