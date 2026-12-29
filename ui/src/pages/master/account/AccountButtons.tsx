// The buttons at the top of the page for a master that is one XTS account.
import { useState } from 'react'
import { FilesIcon, FileTextIcon } from 'lucide-react'
import { AppButton } from '@/components/app/button'
import { accountSource } from '@/lib/engine/account-source'
import { useCanSave } from '@/lib/engine/live'
import { toastFailure } from '@/lib/toast'
import type { AccountOpen } from './open'

export function AccountButtons({ master, onOpen }: { master: number; onOpen: (open: AccountOpen) => void }) {
  const canSave = useCanSave()
  const [isReading, setIsReading] = useState(false)
  const testRead = async () => {
    setIsReading(true)
    try {
      onOpen({ dialog: 'account_read', read: await accountSource.testReadSaved(master) })
    } catch (e) {
      toastFailure('The test read was not done', e)
    } finally {
      setIsReading(false)
    }
  }
  return (
    <>
      <AppButton disabled={!canSave} onClick={() => onOpen({ dialog: 'account_files' })}>
        <FilesIcon />
        Compare with the files
      </AppButton>
      <AppButton busy={isReading} disabled={!canSave} onClick={() => void testRead()}>
        <FileTextIcon />
        Test read
      </AppButton>
    </>
  )
}
