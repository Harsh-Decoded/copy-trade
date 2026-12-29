// The button Download in the head of a page that shows records.
import { useState } from 'react'
import { DownloadIcon } from 'lucide-react'
import { AppButton } from '@/components/app/button'
import { DownloadDialog } from './DownloadDialog'
import type { Sheet } from './draft'

/** `ticked` is what the page itself shows, `day` the day it shows it of. */
export function DownloadButton({ ticked, day }: { ticked: Sheet[]; day: string }) {
  const [open, setOpen] = useState(false)
  return (
    <>
      <AppButton onClick={() => setOpen(true)}>
        <DownloadIcon />
        Download
      </AppButton>
      {open && <DownloadDialog ticked={ticked} day={day} onClose={() => setOpen(false)} />}
    </>
  )
}
