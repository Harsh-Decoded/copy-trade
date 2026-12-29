// Another address for the main PC, or the same one once more (part 10, rule 28).
import { useState } from 'react'
import { RotateCwIcon } from 'lucide-react'
import { AppButton } from '@/components/app/button'
import { TextField } from '@/components/app/fields'
import { Refusal } from '@/components/app/note'
import { useSubmit } from '@/hooks/use-submit'
import { office } from '@/lib/engine/office'

export function AddressForm({ mainPc }: { mainPc: string }) {
  const [address, setAddress] = useState(mainPc)
  const { busy, refusal, fields, run } = useSubmit()
  const isOther = address.trim() !== mainPc
  const isEmpty = address.trim() === ''
  const go = () => !isEmpty && void run(() => (isOther ? office.changeAddress(address) : office.tryNow()))
  return (
    <div className="grid gap-2">
      <div className="flex items-start gap-2">
        <TextField
          label="Main PC"
          value={address}
          onChange={setAddress}
          hint="Settings, Office PCs on the main PC shows its name and address"
          error={fields.address}
          disabled={busy}
          onKeyDown={(e) => {
            if (e.key !== 'Enter') return
            e.preventDefault()
            go()
          }}
        />
        <AppButton className="mt-[23px] h-9" kind="primary" busy={busy} disabled={isEmpty} onClick={go}>
          <RotateCwIcon />
          {isOther ? 'Save and try' : 'Try now'}
        </AppButton>
      </div>
      <Refusal error={refusal} title="The address was not changed" />
    </div>
  )
}
