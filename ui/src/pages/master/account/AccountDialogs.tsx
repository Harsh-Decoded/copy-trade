// The open dialog of a master that is one XTS account.
import { AskDialog } from '@/components/app/dialog'
import { accountSource } from '@/lib/engine/account-source'
import type { MasterView } from '@/lib/engine/types'
import { useChosenMaster } from '../chosen'
import { AccountDialog } from './AccountDialog'
import { AccountReadDialog } from './AccountReadDialog'
import { DecideDialog } from './DecideDialog'
import { FilesDialog } from './FilesDialog'
import type { AccountOpen } from './open'

type Props = { master: MasterView; open: AccountOpen; onClose: () => void }

export function AccountDialogs({ master: { account, in_the_way: inTheWay }, open, onClose }: Props) {
  const master = useChosenMaster()
  if (open.dialog === 'account') return <AccountDialog saved={account} inTheWay={inTheWay} onClose={onClose} />
  if (!account) return null
  switch (open.dialog) {
    case 'account_read':
      return <AccountReadDialog read={open.read} back="Close" onBack={onClose} />
    case 'account_files':
      return <FilesDialog account={account.account} onClose={onClose} />
    case 'account_decide':
      return <DecideDialog account={account} about={open.about} onClose={onClose} />
    case 'account_go_on':
      return (
        <AskDialog
          title="Go on with the app’s count?"
          about="Today’s trades of the master go to its clients without the comparison with the broker."
          action="Go on"
          onAction={() => accountSource.goOn(master)}
          onClose={onClose}
        >
          <ul className="flex list-disc flex-col gap-[3px] pl-[18px]">
            <li>The positions of earlier days stay as the app counted them. Compare them with the dealer software first.</li>
            <li>The next trading day they are compared with the broker again.</li>
          </ul>
        </AskDialog>
      )
  }
}
