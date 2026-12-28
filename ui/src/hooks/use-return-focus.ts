import { useEffect } from 'react'

const DIALOG = '[role=dialog]'

/** What opened the dialog on the page. One dialog may open the next, and closing the last one goes back to the start. */
let opener: HTMLElement | null = null

function rememberOpener() {
  const active = document.activeElement
  if (!(active instanceof HTMLElement) || active === document.body || active.closest(DIALOG)) return
  const menu = active.closest('[role=menu]')
  // An item of a menu is gone by then; the button that opened the menu is not.
  opener = menu ? document.getElementById(menu.getAttribute('aria-labelledby') ?? '') : active
}

/**
 * Gives the keyboard back to the control that opened a dialog once it closes. The dialogs are only on the page while they
 * are open, so the stock dialog has no time to do it.
 */
export function useReturnFocus() {
  useEffect(() => {
    rememberOpener()
    return () => {
      // After the dialog has gone from the page, unless another one took its place.
      setTimeout(() => {
        if (!document.querySelector(DIALOG) && opener?.isConnected) opener.focus()
      })
    }
  }, [])
}
