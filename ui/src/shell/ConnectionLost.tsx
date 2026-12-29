// The layer over the pages of an office PC while the main PC is not heard (part 10, rule 25). The page behind it stays
// as it is, with everything that was typed, and nothing of it can be pressed.
import { useLayoutEffect, useRef } from 'react'
import { WifiOffIcon } from 'lucide-react'
import { AppButton } from '@/components/app/button'
import { engine } from '@/lib/engine/api'
import type { OfficePc } from '@/lib/engine/office'
import { fmtClock } from '@/lib/format'
import { AddressForm } from './AddressForm'

/** The dialog of the browser itself: it lies over every other dialog, and what is behind it cannot get the focus. */
export function ConnectionLost({ pc }: { pc: OfficePc & { lost_since: string } }) {
  const layer = useRef<HTMLDialogElement>(null)
  // Before React takes the layer away: only a dialog that is closed while it is there gives the focus back.
  useLayoutEffect(() => {
    const dialog = layer.current
    if (!dialog) return
    dialog.showModal()
    // The browser gives the focus to the first field. Whoever was typing would go on in the address of the main PC.
    dialog.focus()
    // Escape belongs neither to this layer nor to a dialog behind it, which would close and lose what was typed.
    const keep = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return
      e.preventDefault()
      e.stopPropagation()
    }
    const stay = (e: Event) => e.preventDefault()
    window.addEventListener('keydown', keep, { capture: true })
    dialog.addEventListener('cancel', stay)
    return () => {
      window.removeEventListener('keydown', keep, { capture: true })
      dialog.removeEventListener('cancel', stay)
      dialog.close()
    }
  }, [])
  return (
    <dialog
      ref={layer}
      tabIndex={-1}
      aria-labelledby="connection-lost"
      className="m-auto w-[480px] max-w-[calc(100vw-2rem)] rounded-xl border bg-card p-5 text-xs text-foreground shadow-lg outline-none backdrop:bg-background/70"
    >
      <div className="flex flex-col gap-3.5">
        <div className="flex items-start gap-3">
          <WifiOffIcon aria-hidden="true" className="mt-0.5 size-5 shrink-0 text-destructive" />
          <div>
            <h2 id="connection-lost" className="text-base leading-[22px] font-semibold">
              No connection to the main PC
            </h2>
            <p role="alert" className="mt-0.5 text-muted-foreground">
              Since {fmtClock(pc.lost_since)}. What you see may be old, and no button works until it is back.
            </p>
          </div>
        </div>
        <p>
          The main PC mirrors by itself and does not need this PC for it. This PC tries again by itself; within 10 minutes you go on without a new
          log in. If you had just pressed a button, look at the page first: it may have been done.
        </p>
        <AddressForm key={pc.main_pc} mainPc={pc.main_pc} />
        <div className="flex justify-end border-t pt-3.5">
          <AppButton onClick={() => void engine.logOut()}>Log out on this PC</AppButton>
        </div>
      </div>
    </dialog>
  )
}
