// A folder of the main PC, typed or chosen in the folder window of Windows. That window is only there (part 10, rule 30).
import { useState } from 'react'
import { FolderIcon } from 'lucide-react'
import { engine } from '@/lib/engine/api'
import { useOffice } from '@/lib/engine/live'
import { toastFailure } from '@/lib/toast'
import { AppButton } from './button'
import { TextField } from './fields'

type Props = {
  label: string
  value: string
  onChange: (folder: string) => void
  hint?: string
  error?: string
  placeholder?: string
  disabled?: boolean
  autoFocus?: boolean
  onBlur?: () => void
  /** Also told when the folder came from the folder window, where it is finished at once. */
  onChosen?: (folder: string) => void
}

export function FolderField({ disabled, onChosen, ...field }: Props) {
  const [choosing, setChoosing] = useState(false)
  const isMainPc = useOffice() === null
  const browse = async () => {
    setChoosing(true)
    try {
      const chosen = await engine.chooseMasterFolder(field.value)
      if (chosen === null) return
      field.onChange(chosen)
      onChosen?.(chosen)
    } catch (e) {
      toastFailure('The folder window did not open', e)
    } finally {
      setChoosing(false)
    }
  }
  if (!isMainPc) {
    const hint = ['A folder as the main PC sees it', field.hint].filter(Boolean).join('. ')
    return <TextField {...field} hint={hint} disabled={disabled} />
  }
  return (
    <div className="flex items-start gap-2">
      <TextField {...field} disabled={disabled} />
      <AppButton className="mt-[23px] h-9" busy={choosing} disabled={disabled} onClick={() => void browse()} aria-label={`Browse for: ${field.label}`}>
        <FolderIcon />
        Browse
      </AppButton>
    </div>
  )
}
