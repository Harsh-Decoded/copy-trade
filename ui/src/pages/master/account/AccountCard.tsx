// The XTS account of a master: the log in it is read through, what each segment says, and the earlier positions.
import { StateBadge, markTone } from '@/components/app/badges'
import { AppButton } from '@/components/app/button'
import { Panel } from '@/components/app/page'
import { useNow } from '@/hooks/use-now'
import { useToday } from '@/hooks/use-today'
import { accountSource, type AccountSource } from '@/lib/engine/account-source'
import { useCanSave } from '@/lib/engine/live'
import { toastFailure } from '@/lib/toast'
import { useChosenMaster } from '../chosen'
import { SegmentTable } from '../SegmentTable'
import { comparedWords, othersWords, readWords } from './words'

export function AccountCard({ account, maySet, may, onChange }: { account: AccountSource; maySet: boolean; may: boolean; onChange: () => void }) {
  const master = useChosenMaster()
  const now = useNow(1000)
  const today = useToday()
  const canSave = useCanSave()
  const others = othersWords(account)
  const again = () => void accountSource.compareAgain(master).catch((e: unknown) => toastFailure('The positions are not compared again', e))
  return (
    <Panel aria-label="XTS account">
      <div className="flex items-center gap-2.5 px-3.5 py-2.5">
        <div className="min-w-0 flex-1">
          <h2 className="text-sm font-medium">
            XTS account <span className="font-normal text-muted-foreground">· account {account.account}</span>
          </h2>
          <div className="truncate text-2xs text-muted-foreground" title={account.log_in}>
            Log in: {account.log_in} · {readWords(account, now, today)}
          </div>
        </div>
        <StateBadge tone={markTone(account.mark)}>{account.mark.words}</StateBadge>
        {maySet && (
          <AppButton size="small" disabled={!canSave} aria-label="Change the XTS account" onClick={onChange}>
            Change
          </AppButton>
        )}
      </div>
      <SegmentTable label="XTS account by segment" state="State" segments={account.segments} />
      <div className="flex items-center justify-between gap-2.5 border-t px-3.5 py-2 text-2xs text-muted-foreground">
        <div>
          <div>{comparedWords(account, today)}</div>
          {others && <div>{others}</div>}
        </div>
        {may && (
          <AppButton size="small" kind="quiet" disabled={!canSave} aria-label="Compare the earlier positions again" onClick={again}>
            Compare again
          </AppButton>
        )}
      </div>
    </Panel>
  )
}
