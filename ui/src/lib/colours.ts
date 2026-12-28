// Dark or light: `data-mode` on <html>. The choice belongs to the person and lives in the database; the last one is
// also kept on this PC, so the log in page opens in the same colours. Dark is the start (decision 0011).
import type { Colours } from './engine/types'

const KEY = 'app.colours'
const windowsIsDark = matchMedia('(prefers-color-scheme: dark)')

export const COLOURS: { value: Colours; words: string }[] = [
  { value: 'dark', words: 'Dark' },
  { value: 'light', words: 'Light' },
  { value: 'system', words: 'Same as Windows' },
]

function last(): Colours {
  const kept = localStorage.getItem(KEY)
  return COLOURS.find((c) => c.value === kept)?.value ?? 'dark'
}

let chosen: Colours = last()

function apply() {
  const dark = chosen === 'system' ? windowsIsDark.matches : chosen === 'dark'
  document.documentElement.dataset.mode = dark ? 'dark' : 'light'
}

export const colours = {
  /** Call once before the first render. */
  init() {
    apply()
    windowsIsDark.addEventListener('change', apply)
  },
  /** Shows a person's colours. */
  use(next: Colours) {
    chosen = next
    localStorage.setItem(KEY, next)
    apply()
  },
}
