// What the set-up guide says about each step. What is there or missing comes from the engine.
import type { GuideStep, StepId } from '@/lib/engine/guide'

type StepWords = {
  /** In the list of steps. */
  name: string
  /** Over the step itself. */
  title: string
  about: string
  points: { title: string; lines: string[] }
  /** What the app looks for. */
  done_when: string
}

export const STEP: Record<StepId, StepWords> = {
  users: {
    name: 'Office users',
    title: 'Add the people of your office',
    about: 'Each person logs in with an own user ID, so the records say who did what.',
    points: {
      title: 'Have this ready',
      lines: ['The name of each person, and a user ID for each', 'The right of each: Everything, Daily work or Only look', 'A first password, which the person changes at the first log in'],
    },
    done_when: 'You can leave this out now and add people later.',
  },
  master: {
    name: 'Master',
    title: 'Set up the master',
    about: 'The app reads the master’s trades from the trade files of your dealer software, or from one XTS account.',
    points: {
      title: 'Have this ready',
      lines: ['The folder with the XTS or GETS trade files, as the main PC reaches it', 'The account whose trades are mirrored, as the files write it', 'For an XTS account instead of files: its XTS log in, so do the next step first'],
    },
    done_when: 'This step is done when the app has read the trades of a master.',
  },
  log_in: {
    name: 'XTS log in',
    title: 'Add the XTS log in',
    about: 'The clients trade through a key of the XTS Interactive API: a dealer’s key for many clients, or a client’s own key.',
    points: {
      title: 'Have this ready',
      lines: ['The address of the broker’s XTS server', 'The key and the secret of the Interactive API'],
    },
    done_when: 'This step is done when the broker accepts the key.',
  },
  clients: {
    name: 'Clients',
    title: 'Add the clients',
    about: 'Each client gets the master’s trades in an own size. You switch a client on when you are ready.',
    points: {
      title: 'Have this ready',
      lines: ['The client code, as the broker writes it', 'The size, for example 1x or 3 lots', 'The largest position and the largest order you allow'],
    },
    done_when: 'This step is done when at least one client is there and switched on.',
  },
  market_data: {
    name: 'Market Data',
    title: 'Connect Market Data',
    about: 'It brings the live prices for the price limit of each order, and every morning the contract list with the lot sizes.',
    points: {
      title: 'Have this ready',
      lines: ['The address of the broker’s XTS server', 'The key and the secret of the Market Data API. They are not the same as those of the log in'],
    },
    done_when: 'This step is done when the broker accepts the key.',
  },
  rules: {
    name: 'Order rules and limits',
    title: 'Look at the order rules and limits',
    about: 'The app starts with the usual rules. Look at them once, and change what is different at your office.',
    points: {
      title: 'What you find there',
      lines: ['How far from the last price an order may go', 'How many orders may open positions in one minute', 'Until when intraday positions are opened', 'When the app shows a message or plays a sound', 'The largest loss and profit of a client’s day are on the page Risk. Nobody has one until you set it.'],
    },
    done_when: 'This step is done when you have opened the rules from here, or saved them.',
  },
  end_of_day: {
    name: 'End of day and backup',
    title: 'Check the end of the day and make the first backup',
    about: 'After the market the app writes the report of the day and saves everything it knows in a backup.',
    points: {
      title: 'What to do',
      lines: ['Choose a second folder for the backups, best on another PC', 'Press Back up now', 'Look at the time and the folder of the report', 'Switch on the start with Windows, if the main PC is switched off at night'],
    },
    done_when: 'This step is done when there is one good backup. The app loads each backup and counts it.',
  },
  start: {
    name: 'Start in TEST',
    title: 'Start in TEST',
    about: 'The app follows the real trades of the master and makes pretend orders. Nothing goes to a broker.',
    points: { title: 'How to go on', lines: ['Press Start on the Dashboard. The guide never starts anything itself.', 'Compare the positions with your dealer software for some days.'] },
    done_when: 'The app looks at everything again before each start.',
  },
}

/** `3 of 8 steps are done` */
export const progressWords = (steps: GuideStep[]): string => `${steps.filter((step) => step.is_done).length} of ${steps.length} steps are done`

/** Where a person goes on: the first step that is needed and open; when nothing is needed any more, the last one. */
export const nextStep = (steps: GuideStep[]): GuideStep | undefined => steps.find((step) => !step.is_done && !step.can_be_left_out) ?? steps.at(-1)
