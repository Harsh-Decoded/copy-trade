// Asks before a page with changes that are not saved is left, by the menu, a tab or a link.
import { useBlocker } from '@tanstack/react-router'
import { AskDialog } from './dialog'

export function LeaveGuard({ when }: { when: boolean }) {
  // Closing the window only hides it, so nothing is lost there.
  const { status, proceed, reset } = useBlocker({ shouldBlockFn: () => when, withResolver: true, enableBeforeUnload: false })
  if (status !== 'blocked') return null
  return (
    <AskDialog
      title="Leave without saving?"
      about="What you changed on this page is not saved yet."
      action="Leave without saving"
      keep="Stay here"
      onAction={async () => proceed()}
      onClose={reset}
    />
  )
}
