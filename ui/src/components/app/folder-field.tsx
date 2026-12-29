// A folder, typed or chosen in the folder window of Windows.
import { useState } from 'react'
import { FolderIcon } from 'lucide-react'
import { engine } from '@/lib/engine/api'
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
}

export function FolderField({ disabled, ...field }: Props) {
  const [choosing, setChoosing] = useState(false)
  const browse = async () => {
    setChoosing(true)
    try {
      const chosen = await engine.chooseMasterFolder(field.value)
      if (chosen !== null) field.onChange(chosen)
    } catch (e) {
      toastFailure('The folder window did not open', e)
    } finally {
      setChoosing(false)
    }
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
