// The master that the page shows; its dialogs and tables work on this one.
import { createContext, use } from 'react'

export const ChosenMaster = createContext<number | null>(null)

export function useChosenMaster(): number {
  const id = use(ChosenMaster)
  if (id === null) throw new Error('No master is chosen here')
  return id
}
