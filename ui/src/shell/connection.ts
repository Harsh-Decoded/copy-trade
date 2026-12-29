// What is wrong with the connection of an office PC, and what helps.
import { brand } from '@/lib/brand'
import type { Connection } from '@/lib/engine/office'

export type Trouble = {
  title: string
  words: string
  /** What the page offers first. */
  helps: 'wait' | 'address' | 'code' | 'install'
}

export function troubleOf(connection: Connection, mainPc: string): Trouble {
  switch (connection.is) {
    case 'looking':
    case 'connected':
      return { title: 'Looking for the main PC', words: `This PC looks for ${mainPc}.`, helps: 'wait' }
    case 'lost':
      return {
        title: 'No connection to the main PC',
        words: `${mainPc} does not answer any more. This PC tries again by itself.`,
        helps: 'address',
      }
    case 'not_reached':
      return {
        title: 'No connection to the main PC',
        words: `${connection.words} This PC tries again by itself. Is the main PC on, and is ${brand.product} open there?`,
        helps: 'address',
      }
    case 'other_pc':
      return {
        title: 'Another PC answers',
        words: `The PC at ${mainPc} is not the main PC that this one was connected to. Type the right address. If the main PC is a new one, connect with a new code.`,
        helps: 'address',
      }
    case 'not_let_in':
      return { title: 'This PC is not let in', words: connection.words, helps: 'code' }
    case 'other_version':
      return { title: 'The two PCs have different versions', words: connection.words, helps: 'install' }
  }
}
