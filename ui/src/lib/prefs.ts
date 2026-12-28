// What this PC remembers about the looks of the window: the narrow page list and the columns a table shows. Nothing of
// it belongs to a person or matters when lost.
import { createStore, useStore } from './store'

type Prefs = Record<string, unknown>

const KEY = 'app.prefs'

function read(): Prefs {
  try {
    const kept: unknown = JSON.parse(localStorage.getItem(KEY) ?? '{}')
    return kept && typeof kept === 'object' && !Array.isArray(kept) ? (kept as Prefs) : {}
  } catch {
    return {}
  }
}

const store = createStore<Prefs>(read())

/** One preference with its start value, and its setter. A kept value of another kind is passed over. */
export function usePref<T>(key: string, start: T, isValid: (v: unknown) => v is T): [T, (v: T) => void] {
  const kept = useStore(store)[key]
  const set = (value: T) => {
    const next = { ...store.get(), [key]: value }
    store.set(next)
    localStorage.setItem(KEY, JSON.stringify(next))
  }
  return [isValid(kept) ? kept : start, set]
}

export const isBool = (v: unknown): v is boolean => typeof v === 'boolean'
export const isStrings = (v: unknown): v is string[] => Array.isArray(v) && v.every((x) => typeof x === 'string')
