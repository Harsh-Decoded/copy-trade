// What a person must know or do about an XTS account, each with the button for it.
import type { ReactNode } from 'react'
import { Link } from '@tanstack/react-router'
import { AppButton } from '@/components/app/button'
import { Banner } from '@/components/app/note'
import { useToday } from '@/hooks/use-today'
import type { AccountNotice, AccountSource } from '@/lib/engine/account-source'
import { accountSource } from '@/lib/engine/account-source'
import { engine } from '@/lib/engine/api'
import { useCanSave } from '@/lib/engine/live'
import { toastFailure } from '@/lib/toast'
import { useChosenMaster } from '../chosen'
import type { AccountOpen } from './open'
import { accountNoticeWords } from './words'

function Notice({ notice, account, may, onOpen, onLines }: { notice: AccountNotice; account: AccountSource; may: boolean; onOpen: (open: AccountOpen) => void; onLines?: () => void }) {
  const master = useChosenMaster()
  const today = useToday()
  const canSave = useCanSave()
  const { tone, title, text } = accountNoticeWords(notice, account.log_in, today)
  const end = (): ReactNode => {
    if (notice.about === 'not_read') {
      return (
        onLines && (
          <AppButton size="small" onClick={onLines}>
            Show them
          </AppButton>
        )
      )
    }
    if (notice.about === 'no_contracts') {
      return (
        <AppButton size="small" nativeButton={false} render={<Link to="/market-data" />}>
          Open Market Data
        </AppButton>
      )
    }
    if (!may) return null
    switch (notice.about) {
      case 'logged_out':
        return (
          <AppButton
            size="small"
            kind="primary"
            disabled={!canSave}
            onClick={() => void engine.logInToXts(account.log_in_id).catch((e: unknown) => toastFailure(`${account.log_in} was not logged in`, e))}
          >
            {notice.why === 'logged_out' ? 'Log in' : 'Log in again'}
          </AppButton>
        )
      case 'different':
      case 'missing':
        return (
          <AppButton size="small" kind="primary" disabled={!canSave} onClick={() => onOpen({ dialog: 'account_decide', about: notice.about })}>
            Compare
          </AppButton>
        )
      case 'not_compared':
        return (
          <span className="flex gap-1.5">
            <AppButton
              size="small"
              disabled={!canSave}
              onClick={() => void accountSource.compareAgain(master).catch((e: unknown) => toastFailure('The positions are not compared again', e))}
            >
              Compare again
            </AppButton>
            <AppButton size="small" disabled={!canSave} onClick={() => onOpen({ dialog: 'account_go_on' })}>
              Go on with the app’s count
            </AppButton>
          </span>
        )
      default:
        return null
    }
  }
  return (
    <Banner tone={tone} title={title} end={end()}>
      {text}
    </Banner>
  )
}

export function AccountNotices({ account, may, onOpen, onLines }: { account: AccountSource; may: boolean; onOpen: (open: AccountOpen) => void; onLines?: () => void }) {
  return account.notices.map((notice) => <Notice key={notice.about} notice={notice} account={account} may={may} onOpen={onOpen} onLines={onLines} />)
}
