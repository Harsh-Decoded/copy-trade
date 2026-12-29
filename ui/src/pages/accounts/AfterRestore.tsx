// After a restore on a new PC the clients are back, but not the XTS keys: they never leave the PC they were typed on.
import { useQuery } from '@tanstack/react-query'
import { Banner } from '@/components/app/note'
import { madeWords } from '@/lib/backups'
import { backupsQuery } from '@/lib/engine/daily'
import type { AccountsNotice } from '@/lib/engine/types'

export function AfterRestore({ notices }: { notices: AccountsNotice[] }) {
  const restore = useQuery(backupsQuery).data?.last_restore
  if (!restore?.on_new_pc || !notices.some((notice) => notice.about === 'key_refused')) return null
  return (
    <Banner tone="warning" title={`Restored from the backup of ${madeWords({ made_at: restore.backup_made_at })}`}>
      A backup never holds XTS keys. Type the key of each log in again under Change, and the one on the page Market Data; the app tests them. Mirroring stays stopped until you press Start.
    </Banner>
  )
}
