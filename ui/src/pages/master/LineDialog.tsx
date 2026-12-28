// A line of a trade file as it is written there.
import { AppButton } from '@/components/app/button'
import { AppDialog } from '@/components/app/dialog'
import { useSubmit } from '@/hooks/use-submit'
import { Refusal } from '@/components/app/note'
import { engine } from '@/lib/engine/api'
import { useCanSave, useMe } from '@/lib/engine/live'
import type { MasterLine } from '@/lib/engine/types'
import { useChosenMaster } from './chosen'

export function LineDialog({ line, onClose }: { line: MasterLine; onClose: () => void }) {
  const chosen = useChosenMaster()
  const { busy, refusal, run } = useSubmit()
  const canSave = useCanSave()
  const may = useMe().may.includes('daily_work')
  const mark = async () => {
    if (await run(() => engine.markLineSeen(chosen, line.id))) onClose()
  }
  return (
    <AppDialog
      title={line.line === null ? line.file : `${line.file}, line ${line.line.toLocaleString('en-IN')}`}
      about={line.reason}
      width={640}
      busy={busy}
      onClose={onClose}
      buttons={
        <>
          <AppButton kind="quiet" disabled={busy} onClick={onClose}>
            Close
          </AppButton>
          {may && !line.seen_at && (
            <AppButton kind="primary" busy={busy} disabled={!canSave} onClick={() => void mark()}>
              Mark as seen
            </AppButton>
          )}
        </>
      }
    >
      <Refusal error={refusal} title="The line was not marked as seen" />
      <pre className="max-h-60 overflow-auto rounded-lg border bg-muted p-3 font-mono text-[0.78125rem] break-all whitespace-pre-wrap">{line.text}</pre>
    </AppDialog>
  )
}
