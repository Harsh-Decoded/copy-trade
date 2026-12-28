// The app's dialog over the stock one: title, one line under it, the body, and the buttons at the right. Escape, the
// ground and Cancel close it, but not while it saves. AskDialog is the question before an action that takes something
// away; its button says the action.
import type { ReactNode, SubmitEvent } from 'react'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { useReturnFocus } from '@/hooks/use-return-focus'
import { useSubmit } from '@/hooks/use-submit'
import { cn } from '@/lib/utils'
import { AppButton } from './button'
import { Refusal } from './note'

const WIDTH = {
  440: 'sm:max-w-[440px]',
  520: 'sm:max-w-[520px]',
  640: 'sm:max-w-[640px]',
  700: 'sm:max-w-[700px]',
  780: 'sm:max-w-[780px]',
} as const

export function AppDialog({
  title,
  about,
  width = 440,
  busy = false,
  onClose,
  onSubmit,
  buttons,
  children,
}: {
  title: string
  about: ReactNode
  width?: keyof typeof WIDTH
  busy?: boolean
  onClose: () => void
  /** Enter in a field sends the form. */
  onSubmit?: () => void
  buttons: ReactNode
  children?: ReactNode
}) {
  useReturnFocus()
  const submit = (e: SubmitEvent<HTMLFormElement>) => {
    e.preventDefault()
    onSubmit?.()
  }
  return (
    <Dialog open onOpenChange={(open) => !open && !busy && onClose()}>
      <DialogContent
        showCloseButton={false}
        // useReturnFocus does it.
        finalFocus={false}
        className={cn('max-h-[calc(100dvh-2rem)] overflow-y-auto p-5', WIDTH[width])}
      >
        <form onSubmit={submit} className="flex flex-col gap-3.5" noValidate>
          <DialogHeader className="gap-0.5">
            <DialogTitle className="text-base leading-[22px] font-semibold">{title}</DialogTitle>
            <DialogDescription>{about}</DialogDescription>
          </DialogHeader>
          {children}
          <DialogFooter className="pt-1">{buttons}</DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

/** A panel at the right edge for something long that belongs to one line of the page behind it. */
export function SidePanel({ title, about, onClose, children }: { title: string; about: ReactNode; onClose: () => void; children: ReactNode }) {
  useReturnFocus()
  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent
        finalFocus={false}
        className="top-0 right-0 left-auto h-dvh w-[560px] max-w-full translate-x-0 translate-y-0 content-start gap-3 overflow-y-auto rounded-none p-5 sm:max-w-full data-closed:zoom-out-100 data-open:zoom-in-100"
      >
        <DialogHeader className="gap-0.5 pr-8">
          <DialogTitle className="text-base leading-[22px] font-semibold">{title}</DialogTitle>
          <DialogDescription>{about}</DialogDescription>
        </DialogHeader>
        {children}
      </DialogContent>
    </Dialog>
  )
}

export function AskDialog({
  title,
  about,
  action,
  kind = 'danger',
  keep = 'Cancel',
  onAction,
  onClose,
  width,
  children,
}: {
  title: string
  about: ReactNode
  action: string
  /** Red unless it takes nothing away. */
  kind?: 'danger' | 'primary'
  keep?: string
  onAction: () => Promise<unknown>
  onClose: () => void
  width?: keyof typeof WIDTH
  children?: ReactNode
}) {
  const { busy, refusal, run } = useSubmit()
  const act = async () => {
    if (await run(onAction)) onClose()
  }
  return (
    <AppDialog
      title={title}
      about={about}
      width={width}
      busy={busy}
      onClose={onClose}
      buttons={
        <>
          <AppButton disabled={busy} onClick={onClose}>
            {keep}
          </AppButton>
          <AppButton kind={kind} busy={busy} onClick={() => void act()}>
            {action}
          </AppButton>
        </>
      }
    >
      {children}
      <Refusal error={refusal} />
    </AppDialog>
  )
}
