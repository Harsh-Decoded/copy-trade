// One kind of trade file: its switch, its account and folder, and what each segment's file says today.
import { StateBadge, markTone } from '@/components/app/badges'
import { AppButton } from '@/components/app/button'
import { Panel } from '@/components/app/page'
import { Switch } from '@/components/ui/switch'
import { useNow } from '@/hooks/use-now'
import { engine } from '@/lib/engine/api'
import type { SourceView } from '@/lib/engine/types'
import { toastFailure } from '@/lib/toast'
import { useChosenMaster } from './chosen'
import { SegmentTable } from './SegmentTable'
import { kindWords, readWords } from './words'

export function SourceCard({ source, maySet, canSave, onChange }: { source: SourceView; maySet: boolean; canSave: boolean; onChange: () => void }) {
  const chosen = useChosenMaster()
  const now = useNow(1000)
  const name = `${kindWords(source.kind)} files`
  const flip = (on: boolean) =>
    void engine.switchSource(chosen, source.kind, on).catch((e: unknown) => toastFailure(`${name} were not switched ${on ? 'on' : 'off'}`, e))
  return (
    <Panel aria-label={name}>
      <div className="flex items-center gap-2.5 px-3.5 py-2.5">
        <Switch checked={source.is_on} disabled={!maySet || !canSave} onCheckedChange={flip} aria-label={name} />
        <div className="min-w-0 flex-1">
          <h2 className="text-sm font-medium">
            {name} <span className="font-normal text-muted-foreground">· account {source.account}</span>
          </h2>
          <div className="truncate text-2xs text-muted-foreground" title={source.folder}>
            {source.folder} · {readWords(source, now)}
          </div>
        </div>
        <StateBadge tone={markTone(source.mark)}>{source.mark.words}</StateBadge>
        {maySet && (
          <AppButton size="small" disabled={!canSave} aria-label={`Change ${name}`} onClick={onChange}>
            Change
          </AppButton>
        )}
      </div>
      <SegmentTable label={`${name} by segment`} state="File" segments={source.segments} />
    </Panel>
  )
}
