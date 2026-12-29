// The parts built so far in the real app: the built window with its engine and a real PostgreSQL, driven as a person does
// it, from the first admin to the log out. Run it with "just e2e", which builds the app first. It needs "just db-up",
// tauri-driver ("cargo install tauri-driver --locked") and the driver of the webview: msedgedriver on Windows,
// WebKitWebDriver on Linux. The WebDriver calls are plain HTTP (W3C WebDriver), so no npm package is needed.
import assert from 'node:assert/strict'
import { execFileSync, spawn } from 'node:child_process'
import { appendFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { connect, createServer } from 'node:net'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { after, before, test } from 'node:test'

const ROOT = resolve(import.meta.dirname, '../..')
const EXE = process.platform === 'win32' ? '.exe' : ''
const APP = join(ROOT, 'target', 'debug', `trade-mirroring${EXE}`)
const FAKE_XTS = join(ROOT, 'target', 'debug', `fake-xts${EXE}`)
const PRODUCT = JSON.parse(readFileSync(join(ROOT, 'brand', 'brand.json'), 'utf8')).product
const WAIT_MS = 30_000

// Made up for this test, in a database that is dropped at the end.
const ADMIN = { id: 'asha', name: 'Asha Mehta', password: 'E2e-first-admin-1', reset: 'E2e-after-reset-4' }
const USER = { id: 'vikram', name: 'Vikram Shah', first: 'E2e-from-admin-2', own: 'E2e-own-choice-3' }

/** A free loopback port, asked from the operating system. */
function freePort() {
  return new Promise((done, fail) => {
    const server = createServer()
    server.once('error', fail)
    server.listen(0, '127.0.0.1', () => {
      const { port } = server.address()
      server.close(() => done(port))
    })
  })
}

const devtool = (...args) =>
  execFileSync('cargo', ['run', '-q', '-p', 'devtool', '--', ...args], { cwd: ROOT, encoding: 'utf8' }).trim()

const sleep = (ms) => new Promise((done) => setTimeout(done, ms))

/** Calls `check` until it returns something truthy, and returns that; fails with `what` after `ms`. */
async function waitFor(what, check, ms = WAIT_MS) {
  const end = Date.now() + ms
  let last
  while (Date.now() < end) {
    try {
      const value = await check()
      if (value) return value
    } catch (error) {
      last = error
    }
    await sleep(50)
  }
  if (browser) await picture('failed').catch(() => {})
  throw new Error(`timed out after ${ms} ms waiting for ${what}${last ? ` (last error: ${last.message})` : ''}`)
}

/** A small W3C WebDriver client for one session. */
function webdriver(port) {
  let session = null
  async function call(method, path, body) {
    const response = await fetch(`http://127.0.0.1:${port}${path}`, {
      method,
      headers: { 'content-type': 'application/json' },
      body: body === undefined ? undefined : JSON.stringify(body),
      signal: AbortSignal.timeout(WAIT_MS),
    })
    const json = await response.json()
    if (!response.ok) throw new Error(`WebDriver ${method} ${path}: ${json.value?.message ?? response.status}`)
    return json.value
  }
  const element = async (xpath) =>
    Object.values(await call('POST', `/session/${session}/element`, { using: 'xpath', value: xpath }))[0]
  return {
    ready: () => call('GET', '/status').then((value) => value?.ready !== false),
    async start(application) {
      const capabilities = { alwaysMatch: { 'tauri:options': { application } } }
      session = (await call('POST', '/session', { capabilities })).sessionId
    },
    script: (source, args = []) => call('POST', `/session/${session}/execute/sync`, { script: source, args }),
    click: async (xpath) => call('POST', `/session/${session}/element/${await element(xpath)}/click`, {}),
    type: async (xpath, text) => call('POST', `/session/${session}/element/${await element(xpath)}/value`, { text }),
    clear: async (xpath) => call('POST', `/session/${session}/element/${await element(xpath)}/clear`, {}),
    value: async (xpath) => call('GET', `/session/${session}/element/${await element(xpath)}/property/value`),
    picture: () => call('GET', `/session/${session}/screenshot`),
    async stop() {
      if (session) await call('DELETE', `/session/${session}`).catch(() => {})
      session = null
    },
  }
}

let driver
let browser
let database
let dataDir
/** The made-up trade files of the dealer software. */
let tradeFolder
/** The second folder of the backups, as another disk of the office. */
let secondFolder
/** Whether the contract list was there, so that a master could be read from the pretend XTS. */
let hasAccountMaster = false
/** The pretend XTS: made-up keys, clients, contracts and prices. */
let xts
/** Its address, and the key and secret that it prints for each log in. */
let broker

const field = (label) => `//*[@data-slot='field'][.//label[normalize-space()='${label}']]//input`
/** Not one in a dialog that is still closing: a press there does nothing. */
const button = (words) => `//button[normalize-space()='${words}' and not(@disabled) and not(ancestor::*[@data-closed])]`
const pageText = () => browser.script('return document.body.innerText')
const see = (words) =>
  waitFor(`“${words}” on the page`, async () => {
    const text = await pageText()
    return (words instanceof RegExp ? words.test(text) : text.includes(words)) ? text : null
  }).catch(async (error) => {
    throw new Error(`${error.message}; the page said:\n${await pageText()}`)
  })
/** Whether it is there and does not stand in a dialog that is still sliding in: that one moves its buttons, and a press misses. */
const standsStill = (xpath) =>
  browser.script(
    "const found = document.evaluate(arguments[0], document, null, XPathResult.FIRST_ORDERED_NODE_TYPE, null).singleNodeValue; return !!found && !(found.closest('[role=dialog]')?.getAnimations() ?? []).some((a) => a.playState === 'running')",
    [xpath],
  )
/** Presses it as soon as it is there and can be pressed. */
const press = (words) => waitFor(`the button “${words}”`, async () => (await standsStill(button(words))) && browser.click(button(words)).then(() => true))
/** Presses it until its dialog is there. A page that has just changed can still move, and a press lands beside the button. */
const opens = (xpath, words) =>
  waitFor(`the dialog “${words}”`, async () => {
    if ((await pageText()).includes(words)) return true
    await browser.click(xpath)
    await sleep(200)
  })
/** Leaves the dialog in front. One that is still sliding in moves its buttons, and a press can miss. */
async function cancel() {
  const front = () => browser.script("return [...document.querySelectorAll('[role=dialog]:not([data-closed])')].at(-1)?.querySelector('h2')?.innerText ?? ''")
  const left = await front()
  await waitFor(`the closed dialog “${left}”`, async () => {
    if ((await front()) !== left) return true
    await browser.click(`(${button('Cancel')})[last()]`)
    await sleep(100)
  })
}
/** Beside the name can stand a number of what waits on the page. */
const openPage = (name) => waitFor(`the page ${name}`, () => browser.click(`//nav//a[span[normalize-space()='${name}']]`).then(() => true))
/** Types again when the page was drawn anew in that moment and put its old text back. */
const fill = (label, text) =>
  waitFor(`“${label}” as it was typed`, async () => {
    await browser.clear(field(label))
    await browser.type(field(label), text)
    return (await browser.value(field(label))) === text
  })
/** Keeps a picture of the window for the papers, when E2E_PICTURES names a folder. */
async function picture(name) {
  if (!process.env.E2E_PICTURES) return
  // A dialog or a panel that is still sliding in is not a picture of the page.
  await sleep(400)
  writeFileSync(join(process.env.E2E_PICTURES, `${name}.png`), await browser.picture(), 'base64')
}
async function logIn(id, password) {
  await see('Forgot your password?')
  await fill('User ID', id)
  await fill('Password', password)
  await press('Log in')
}
async function logOut() {
  await waitFor('your menu', () => browser.click("//button[starts-with(@aria-label, 'Your menu')]").then(() => true))
  await waitFor('Log out', () => browser.click("//*[@role='menuitem'][normalize-space()='Log out']").then(() => true))
  await see('Mirroring goes on as set, also when nobody is logged in.')
}
async function fillKey(server, { key, secret }) {
  await fill('API key', key)
  await fill('Secret key', secret)
  await fill(server, broker.address)
}
/** The body rows of a table, each as its cells. */
const rows = (label) =>
  browser.script(
    'const t = document.querySelector(`table[aria-label="${arguments[0]}"]`); return t ? [...t.tBodies[0].rows].map((r) => [...r.cells].map((c) => c.innerText.trim())) : []',
    [label],
  )

function endWithChildren(pid) {
  try {
    if (process.platform === 'win32') execFileSync('taskkill', ['/PID', String(pid), '/T', '/F'], { stdio: 'ignore' })
    else process.kill(-pid)
  } catch {
    // Already ended.
  }
}

/** Starts the pretend XTS and reads from its first lines where it is and which keys it takes. */
async function startXts() {
  xts = spawn(FAKE_XTS, ['--port', String(await freePort())], { stdio: ['pipe', 'pipe', 'inherit'] })
  let said = ''
  xts.stdout.on('data', (text) => (said += text))
  xts.type = async (line) => {
    const before = said.length
    xts.stdin.write(`${line}\n`)
    return waitFor(`the pretend XTS to do “${line}”`, () => said.endsWith('\n') && said.slice(before).trim())
  }
  await waitFor('the pretend XTS', () => said.includes('Press Ctrl+C'))
  const keyOf = (name) => {
    const [, key, secret] = new RegExp(`^${name}.*: key (\\S+), secret (\\S+)$`, 'm').exec(said)
    return { key, secret }
  }
  return { address: /http:\/\/[\d.:]+/.exec(said)[0], dealer: keyOf('Dealer'), prices: keyOf('Market Data') }
}

before(async () => {
  assert.ok(existsSync(APP), `no app at ${APP}: run "just e2e", which builds it first`)
  assert.ok(existsSync(FAKE_XTS), `no pretend XTS at ${FAKE_XTS}: run "just e2e", which builds it first`)
  assert.ok(process.env.APP_DB_PASSWORD, 'APP_DB_PASSWORD comes from .env: run "just setup", then "just e2e"')
  database = devtool('test-db', 'create')
  dataDir = mkdtempSync(join(tmpdir(), 'app-e2e-'))
  const example = readFileSync(join(ROOT, 'config', 'settings.example.toml'), 'utf8')
  // The keys of the pretend XTS stay in memory, out of this computer's own key store.
  const settings = example
    .replace('name = "mirroring"', `name = "${database}"`)
    .replace('key_store = "system"', 'key_store = "memory"')
  assert.ok(settings.includes(database) && settings.includes('key_store = "memory"'))
  writeFileSync(join(dataDir, 'settings.toml'), settings)

  tradeFolder = mkdtempSync(join(tmpdir(), 'app-e2e-trades-'))
  mkdirSync(join(tradeFolder, 'NSEFO'))
  secondFolder = mkdtempSync(join(tmpdir(), 'app-e2e-second-'))

  broker = await startXts()

  const [port, nativePort] = [await freePort(), await freePort()]
  driver = spawn('tauri-driver', ['--port', String(port), '--native-port', String(nativePort)], {
    env: { ...process.env, APP_DATA_DIR: dataDir },
    stdio: ['ignore', 'ignore', 'inherit'],
    // A process group of its own, so the app can be ended with it: closing the window alone does not quit the app.
    detached: process.platform !== 'win32',
  })
  const failed = new Promise((_, fail) => driver.once('error', (e) => fail(new Error(`cannot start tauri-driver: ${e.message}`))))
  browser = webdriver(port)
  await Promise.race([waitFor('tauri-driver', () => browser.ready()), failed])
  await browser.start(APP)
})

after(async () => {
  await browser?.stop()
  await closeOfficePc()
  if (driver?.pid) endWithChildren(driver.pid)
  xts?.kill()
  if (database) devtool('test-db', 'drop', database)
  for (const folder of [dataDir, tradeFolder, secondFolder]) if (folder) rmSync(folder, { recursive: true, force: true })
})

test('the first start asks for the first admin, who then sees the set-up guide', async () => {
  await see('Create the first admin')
  await fill('User ID', ADMIN.id)
  await fill('Name', ADMIN.name)
  await fill('Password', 'too-simple')
  await fill('Password again', 'too-simple')
  await press('Create admin and log in')
  await see(/3 of these/)
  await fill('Password', ADMIN.password)
  await fill('Password again', ADMIN.password)
  await press('Create admin and log in')
  const guide = await see('Step 2 of 8')
  assert.match(guide, /0 of 8 steps are done/)
  assert.match(guide, /Set up the master/)
  await picture('Guide')
  await openPage('Dashboard')
  await see('0 of 8 steps are done')
  await see('Mirroring is stopped')
  const text = await see(new RegExp(`Latest\\s+\\d\\d:\\d\\d:\\d\\d IST · ${ADMIN.name}`))
  assert.match(text, /TEST/)
})

test('the admin adds a user; the last admin cannot be deleted', async () => {
  await openPage('Users')
  await see('What each right allows')
  await press('New user')
  await see('The person chooses an own password at the first log in.')
  await fill('User ID', USER.id)
  await fill('Name', USER.name)
  await fill('First password', USER.first)
  await browser.click("//label[@data-slot!='field-label' or not(@data-slot)][contains(., 'Daily work')]")
  await press('Add user')
  const row = await waitFor('the new user', async () => (await rows('Users')).find(([id]) => id === USER.id))
  assert.deepEqual(row.slice(1, 5), [USER.name, 'Daily work', 'On', 'Never'])

  await browser.script(`document.querySelector('[aria-label="Change ${ADMIN.id}"]').focus()`)
  await browser.click(`//button[@aria-label='Change ${ADMIN.id}']`)
  await press('Delete user')
  await see(`Delete ${ADMIN.id}?`)
  await press('Delete user')
  await see('This was not done')
  await cancel()
  await cancel()
  // The keyboard is back where it was before the two dialogs.
  await waitFor('the focus', () => browser.script(`return document.activeElement.ariaLabel === 'Change ${ADMIN.id}'`))
  assert.equal((await rows('Users')).length, 2)
})

/** The clock in India as the trade files write it, and the day in the file's name. */
function ist() {
  const [day, month, year, time] = new Date(Date.now() + 330 * 60_000).toUTCString().split(' ').slice(1)
  const number = String(new Date(Date.now() + 330 * 60_000).getUTCMonth() + 1).padStart(2, '0')
  return { moment: `${day} ${month} ${year} ${time}`, name: `${day}${number}${year}_Trade.txt` }
}

/** A contract that expires long after any run of this test. The pretend XTS does not list it. */
const UNLISTED = { expiry: '29DEC2099', strike: 26000, type: 'CE', id: 7000412 }

/** A made-up trade: only the columns that the app reads. */
function trade({ number, side, units, price = '84.35', account = 'TESTM1', contract = UNLISTED }) {
  const cells = Array(27).fill('')
  const filled = { 0: number, 1: 11, 3: contract.symbol ?? 'NIFTY', 4: contract.expiry, 5: contract.strike, 6: contract.type, 13: side === 'buy' ? 1 : 2, 14: units, 15: price, 17: account, 21: ist().moment, 23: contract.id }
  for (const [column, value] of Object.entries(filled)) cells[column] = value
  return `${cells.join(',')}\r\n`
}
const CONTRACT = 'NIFTY 29 Dec 2099 26000 CE'
/** From earlier days, bought, sold and held of the only contract, once they are `wanted`. */
const holds = (wanted) =>
  waitFor(`the position ${wanted}`, async () => {
    const found = (await rows('Positions of the master')).find(([contract]) => contract === CONTRACT)
    return found && JSON.stringify(found.slice(4, 8)) === JSON.stringify(wanted)
  }).catch(async (error) => {
    throw new Error(`${error.message}; the page said:\n${await pageText()}`)
  })

test('the master’s trade files are test read, saved and read on', async () => {
  const file = join(tradeFolder, 'NSEFO', ist().name)
  const first = trade({ number: 1, side: 'buy', units: 130 }) + trade({ number: 2, side: 'buy', units: 65, account: 'ZZ9' })
  writeFileSync(file, first)
  await openPage('Master source')
  await see('No master yet')
  await press('Add a master')
  await fill('Name', 'Dealer')
  await press('Add master')
  await see('No trade files yet')
  await press('Set up XTS files')
  await fill('Folder', tradeFolder)
  await fill('Account code of the master', 'TESTM1')
  await see('Today’s file found, 27 columns')
  await press('Test read')
  await see('2 lines: 1 trade of TESTM1, 1 of other accounts, 0 not read')
  await press('Save and start reading')
  await holds(['0', '130', '0', '+130'])
  await see('Master TESTM1 (XTS files)')

  // A new trade is on the page soon after the dealer software wrote it; half a line is not a trade yet.
  const second = trade({ number: 3, side: 'sell', units: 195 })
  appendFileSync(file, second.slice(0, 40))
  await sleep(500)
  await holds(['0', '130', '0', '+130'])
  const written = Date.now()
  appendFileSync(file, second.slice(40))
  await holds(['0', '130', '195', '−65'])
  assert.ok(Date.now() - written < 3_000, `read ${Date.now() - written} ms after it was written`)

  appendFileSync(file, trade({ number: 4, side: 'buy', units: '6S' }))
  await see('1 new line could not be read')
  await press('Show the lines')
  await press('Mark as seen')
  await see(`Seen by ${ADMIN.name}`)
  assert.ok(!(await pageText()).includes('could not be read'))

  // The dealer software writes the file again and leaves a trade out: a person decides.
  writeFileSync(file, first)
  await see('XTS wrote the NSE F&O file again')
  await press('Compare')
  await see('Before: 2 trades of TESTM1. Now: 1.')
  await press('Use this')
  // The first press can land on the closing dialog.
  const positions = "//*[@role='tab'][starts-with(normalize-space(), 'Positions')]"
  await waitFor('the Positions tab', async () => {
    await browser.click(positions)
    return browser.script("return document.querySelector('[role=tab][aria-selected=true]').innerText.startsWith('Positions')")
  })
  await holds(['0', '130', '0', '+130'])
  assert.equal(readFileSync(file, 'utf8'), first, 'the app never writes to a trade file')
})

test('a second master stands beside the first one, and one without clients can be deleted', async () => {
  await press('Add a master')
  await fill('Name', 'Options desk')
  await press('Add master')
  await see('No trade files yet')
  await press('Set up XTS files')
  await fill('Folder', tradeFolder)
  await fill('Account code of the master', 'TESTM1')
  await press('Test read')
  await see('2 lines: 1 trade of TESTM1, 1 of other accounts, 0 not read')
  await press('Save and start reading')
  // Back in the form, beside the account code.
  await see('TESTM1 is already the master Dealer.')
  await cancel()
  await press('Name or delete')
  await press('Delete')
  await press('Delete the master')
  await waitFor('one master', () => browser.script(`return document.querySelectorAll('[aria-label="Masters"] button').length === 1`))
  await holds(['0', '130', '0', '+130'])
})

const isOn = (label) => browser.script('return document.querySelector(`[role=switch][aria-label="${arguments[0]}"]`)?.ariaChecked === "true"', [label])

test('a log in is saved after a test that worked, and a client after the broker knows it', async () => {
  await openPage('Accounts')
  await see('No XTS log in yet')
  await press('Add log in')
  await fill('Name', 'Office dealer')
  await fillKey('Interactive API server', { ...broker.dealer, secret: broker.dealer.secret.toUpperCase() })
  await press('Test')
  await see('The broker refused the log in')
  await fill('Secret key', broker.dealer.secret)
  await press('Test')
  await see('Dealer log in DEALTEST with 12 clients.')
  await press('Save')
  const logIn = await waitFor('the log in', async () => (await rows('XTS log ins'))[0])
  assert.match(logIn[0], /^Office dealer\s+Not encrypted\s+DEALTEST$/)
  assert.deepEqual(logIn.slice(1, 4), ['Dealer, 12 clients', '0', 'Logged in'])

  await press('Add client')
  await fill('Name', 'Meera Iyer')
  // The master's own code is never a client.
  await fill('Client code', 'TESTM1')
  await press('Test')
  await see('This is a master. It cannot be a client.')
  await fill('Client code', 'TC0101')
  await press('Test')
  await see('TC0101 belongs to this log in')
  await press('Save')
  const client = await waitFor('the client', async () => (await rows('Clients of Dealer'))[0])
  assert.match(client[0], /^Meera Iyer\s+TC0101$/)
  assert.deepEqual(client.slice(1, 6), ['Off', 'Off', 'Office dealer', '1x', 'All'])
  assert.match(client[6], /^₹[\d,]+$/)
  await browser.click("//*[@role='switch'][@aria-label='Mirror for Meera Iyer']")
  await waitFor('the client on', () => isOn('Mirror for Meera Iyer'))
})

/** A contract that is in the contract list, once there is one. */
let listedContract

test('Market Data gives the contract list and live prices of what the master holds', async (t) => {
  await openPage('Market Data')
  await see('Market Data is not set up')
  await press('Set up Market Data')
  await fillKey('Market Data API server', broker.prices)
  await press('Test')
  await see('Market Data log in PRICETEST.')
  await press('Save')
  await see('Connected')
  const lists = await waitFor('the contract list', async () => {
    const found = await rows('Contract list')
    const isLoaded = found.length === 4 && found.every(([, , , state]) => state === 'Loaded')
    return isLoaded || (await pageText()).includes('0 of 500') ? found : null
  })
  if (lists.some(([, , , state]) => state !== 'Loaded')) {
    const [weekday, , , , time] = new Date(Date.now() + 330 * 60_000).toUTCString().split(' ')
    if (/Sat|Sun/.test(weekday) || time < '08:30') return t.skip('XTS has no list of today before 08:30 IST or on a day without trading')
    await waitFor('the contract list', async () => (await rows('Contract list')).every(([, , , state]) => state === 'Loaded'))
  }

  // The contract of the made-up trades is not in the list.
  await openPage('Instruments')
  await see('1 contract of the master is not in today’s list')
  await waitFor('all contracts', async () => (await rows('Contracts')).length > 100)
  const cut = await browser.script("return [...document.querySelectorAll('main section')].filter((s) => s.scrollHeight > s.clientHeight + 1).map((s) => s.ariaLabel)")
  assert.deepEqual(cut, [], 'the page scrolls to its last row')
  await browser.type("//input[@aria-label='Find a contract']", 'nifty 26000 ce')
  const listed = await waitFor('the found contract', async () => (await rows('Contracts')).find(([name]) => /^NIFTY .* 26000 CE$/.test(name)))
  const [day, month, year] = listed[2].split(' ')
  const contract = { expiry: `${day.padStart(2, '0')}${month.toUpperCase()}${year}`, strike: 26000, type: 'CE', id: listed[6].replaceAll(',', '') }
  listedContract = { name: listed[0], ...contract }
  masterTrades(5, 'buy', 65)

  await openPage('Market Data')
  const price = await waitFor('the live price', async () => (await rows('Live prices')).find(([name, , , , , , , state]) => name === listed[0] && state === 'Live'))
  assert.equal(price[2], '+65')
  assert.match(price[3], /^[\d,]+\.\d\d$/)
})

/** The dealer software writes one more trade of the master in the contract of the list. */
const masterTrades = (number, side, units) =>
  appendFileSync(join(tradeFolder, 'NSEFO', ist().name), trade({ number, side, units, contract: listedContract }))

test('mirroring in TEST: a client gets the trades of its master, and a pause is told', async (t) => {
  if (!listedContract) return t.skip('nothing can be mirrored without a contract list of today')
  await openPage('Dashboard')
  await see('Stopped. The trades of the masters are counted, nothing is mirrored.')
  await press('Start')
  const asked = await see('Start mirroring in TEST?')
  assert.match(asked, /The masters already hold 2 positions/)
  await picture('Start')
  await press('Start in TEST')
  await see('TEST: orders are pretend, nothing goes to the broker. Running since')

  // What the master held before the start is not mirrored; what it opens after it was flat is.
  const newest = async () => (await rows('Latest master trades'))[0]?.slice(1).join(' ')
  masterTrades(6, 'sell', 65)
  await waitFor('the exit of the master', async () => /^SELL\s+65 .* No orders$/.test(await newest()))
  masterTrades(7, 'buy', 130)
  await waitFor('the filled trade', async () => /^BUY\s+130 .* 1 filled$/.test(await newest()))
  const [client] = await rows('Result today')
  assert.match(client[0], /^Meera Iyer/)
  assert.match(client[2], /^Same/)
  await picture('Dashboard')

  await openPage('Orders')
  const [bought, sold] = await waitFor('the trades', async () => {
    const all = await rows('What each client received')
    return all.length > 1 ? all : null
  })
  assert.match(bought[2], /^130\s+Filled/)
  assert.match(sold[2], /^No order/)
  await picture('Orders')
  await browser.click("//table[@aria-label='What each client received']/tbody/tr[1]//button")
  assert.match(await see('Pretend order: buy 130, limit'), /Filled 130 at/)
  await picture('One-trade')
  await press('Close')

  await press('Pause')
  await see('Pause mirroring?')
  await picture('Pause')
  await press('Pause now')
  await see('Mirroring is paused')
  masterTrades(8, 'sell', 130)
  await waitFor('the exit that was not sent', async () => (await rows('What each client received'))[0]?.[2]?.includes('Left open'))
  await openPage('Dashboard')
  await see('Mirroring is paused: exits are not sent either')
  await waitFor('the bell', () => browser.click("//button[@aria-label='1 open problem']").then(() => true))
  await picture('Bell')
  await waitFor('the way to all problems', () => browser.click("//a[normalize-space()='All problems']").then(() => true))
  await waitFor('the problem', async () => (await rows('Problems')).length === 1)
  await picture('Problems')
  await press('Resume')
  await press('Resume now')
  await see('Mirroring is running')

  // A client that holds something is not switched off by a slip.
  await openPage('Dashboard')
  masterTrades(9, 'buy', 65)
  await waitFor('the next filled trade', async () => /^BUY\s+65 .* 1 filled$/.test(await newest()))
  await openPage('Accounts')
  await browser.click("//*[@role='switch'][@aria-label='Mirror for Meera Iyer']")
  await see('Switch off Meera Iyer?')
  await cancel()
  await waitFor('the client still on', () => isOn('Mirror for Meera Iyer'))
})

test('a difference is found on Positions and corrected, and a position is closed', async (t) => {
  if (!listedContract) return t.skip('nobody holds anything without a contract list of today')
  await openPage('Positions')
  /** Master, client and state of the only contract in the list. */
  const compared = async () => (await rows('Compared with the master')).find(([name]) => name.startsWith(listedContract.name))?.slice(1, 4)
  const shows = (what, test) => waitFor(what, async () => test((await compared()).join(' | ')))
  // The exit in the pause was not sent, so the client has 130 too many beside the 65 of now.
  await shows('the difference', (row) => row.startsWith('+65 | +195 of +65 | Meera Iyer: '))
  await waitFor('the number in the list of pages', () => browser.script("return [...document.querySelectorAll('nav a')].some((a) => /^Positions\\s*1/.test(a.innerText))"))
  await picture('Positions')
  await press('Correct all differences')
  await see('The positions were read again at')
  await picture('Correct')
  await press('Send pretend order')
  await shows('the same as the master', (row) => row === '+65 | +65 | Matches')
  // With it the problem of the exit that was not sent is over.
  await waitFor('no open problem', () => browser.script("return !document.querySelector('button[aria-label$=\"open problem\"]')"))

  const close = `//button[starts-with(@aria-label, 'Close ${listedContract.name}') and contains(@aria-label, 'of Meera Iyer')]`
  await waitFor('Close', () => browser.click(close).then(() => true))
  await see('The positions were read again at')
  await picture('Close')
  await press('Send pretend order')
  await shows('nothing', (row) => row.startsWith('+65 | 0'))

  await openPage('Dashboard')
  await press('Stop')
  await press('Stop now')
  await see('Mirroring is stopped')
})

test('the guide knows what was set up on the pages', async (t) => {
  if (!listedContract) return t.skip('Market Data is not ready without a contract list of today')
  await openPage('Dashboard')
  // Nobody looked at the rules yet, so the step before the start is still open.
  await see('Next comes “Order rules and limits”.')
  await waitFor('the guide', () => browser.click("//a[normalize-space()='Open the guide']").then(() => true))
  await see('Step 6 of 8')
  await waitFor('the rules', () => browser.click("//a[normalize-space()='Open the rules']").then(() => true))
  await see('Set-up guide: Order rules and limits.')
  await waitFor('the way back', () => browser.click("//a[normalize-space()='Back to the guide']").then(() => true))
  await see(`Looked at by ${ADMIN.name}`)
  await openPage('Orders')
  await see('What each client received')
  assert.ok(!(await pageText()).includes('Back to the guide'), 'the guide does not follow a person who is back in it')
})

test('the limits of a client are set on Risk, and count at once', async () => {
  await openPage('Risk')
  await waitFor('the client', async () => (await rows('Limits for today')).length === 1)
  await browser.click("//button[@aria-label='Change the limits of Meera Iyer']")
  await fill('Largest loss of the day (₹)', '12.5')
  await press('Save')
  await see(/whole rupees/i)
  await fill('Largest loss of the day (₹)', '50000')
  await press('Save')
  await waitFor('the limit', async () => (await rows('Limits for today'))[0][2].includes('50,000'))
  await picture('Risk')
})

test('the rules of the orders are changed on Settings', async () => {
  await openPage('Settings')
  await fill('Limit, percent past the last price', '200')
  await press('Save')
  await see('Use 0.1 to 10 percent with at most two decimals.')
  await fill('Limit, percent past the last price', '3')
  await press('Save')
  await waitFor('the saved rules', () => browser.script(`return [...document.querySelectorAll('button')].some((b) => b.innerText.trim() === 'Undo changes' && b.disabled)`))
  await picture('Settings')
})

test('the report of the day is on its page and in an Excel file', async () => {
  await openPage('Reports')
  // Late in the day the app has already made it by itself.
  await waitFor('the button that makes the report', async () => {
    await browser.click(`(${button('Make it now')} | ${button('Make again')})[1]`)
    return true
  })
  await see(`Made by ${ADMIN.name} at`)
  const [client] = await waitFor('the result of the client', async () => {
    const all = await rows('Result of each client')
    return all.length > 0 ? all : null
  })
  assert.match(client[0], /^Meera Iyer\s+TC0101 · Dealer$/)
  const files = readdirSync(join(dataDir, 'reports'))
  assert.equal(files.length, 1)
  assert.match(files[0], /TEST.*\.xlsx$/)
  await picture('Report')

  // The file window of the computer cannot be driven from here, so this looks only at the window of the app.
  await openPage('Orders')
  await press('Download')
  await see('Download for Excel')
  await see(/1 trading day, \d+ rows?|0 trading days, \d+ rows?/)
  await picture('Download')
  await browser.click("//*[@role='checkbox'][following-sibling::*[normalize-space()='Orders'] or ancestor::label[normalize-space()='Orders']]")
  await browser.click("//*[@role='checkbox'][following-sibling::*[starts-with(normalize-space(), 'Master trades')] or ancestor::label[starts-with(normalize-space(), 'Master trades')]]")
  await see('Nothing to save yet')
  await cancel()
})

/** Opens a section of Settings by its tab. */
async function openSettings(section) {
  await openPage('Settings')
  const tab = `//*[@role='tab'][normalize-space()='${section}']`
  await waitFor(`the section ${section}`, async () => {
    await browser.click(tab)
    return browser.script("return document.querySelector('main [role=tab][aria-selected=true]').innerText.trim() === arguments[0]", [section])
  })
}
const backups = () => browser.script("const t = document.querySelector('table[aria-label^=\"Backups, \"]'); return t ? [...t.tBodies[0].rows].map((r) => r.innerText) : []")

test('a backup is made and stands in both folders', async () => {
  await openSettings('Backup')
  if ((await waitFor('the backups', async () => /No backup yet|Second folder/.exec(await pageText())))[0] === 'No backup yet') {
    await press('Set up the backup')
    await fill('Second folder', secondFolder)
    await press('Save and back up now')
  } else {
    // Late in the day the app has already made the first one by itself.
    await opens("//button[@aria-label='Change the second folder']", 'Second folder of the backups')
    await fill('Second folder', secondFolder)
    await press('Save')
    await press('Back up now')
  }
  await waitFor('the backup', async () => (await backups()).some((row) => row.includes('Saved') && !row.includes('Not saved')))
  // The copies stand in a folder with the name of this PC, so that several PCs can share the second folder.
  const pcs = readdirSync(secondFolder)
  assert.equal(pcs.length, 1, pcs.join())
  const names = readdirSync(join(secondFolder, pcs[0]))
  assert.ok(names.length > 0 && names.every((name) => /^mirroring-backup-.*\.zip$/.test(name)), names.join())
  assert.deepEqual(readdirSync(join(dataDir, 'backups')).filter((name) => names.includes(name)), names)
  await picture('Backup')
})

/** What the pretend broker does with the orders from now on: hold, fill, or refuse with words. */
const brokerDoes = (what) => xts.type(what)

test('LIVE: real orders to the pretend broker, a cancelled one, and the kill switch', async (t) => {
  if (!listedContract) return t.skip('nothing can be mirrored without a contract list of today')
  await openPage('Settings')
  await press('Switch to LIVE')
  await see('Switch the app to LIVE?')
  await picture('To-LIVE')
  await fill('Type LIVE to go on', 'LIVE')
  await press('Switch to LIVE now')
  await see('Real orders go to the broker.')
  await picture('Settings-LIVE')

  await openPage('Dashboard')
  await press('Start')
  await see('Start mirroring in LIVE?')
  await picture('Start-LIVE')
  await press('Go on')
  assert.match(await see('Send real orders?'), /For this client\s+Meera Iyer/)
  await picture('Start-LIVE-names')
  await press('Start in LIVE')
  await see('LIVE: orders go to the broker. Running since')

  // The master holds 65 from before, so the client joins once it was flat.
  const newest = async () => (await rows('Latest master trades'))[0]?.slice(1).join(' ')
  masterTrades(10, 'sell', 65)
  await waitFor('the exit of the master', async () => /^SELL\s+65 .* No orders$/.test(await newest()))
  masterTrades(11, 'buy', 65)
  await waitFor('the filled real order', async () => /^BUY\s+65 .* 1 filled$/.test(await newest()))
  await picture('Dashboard-LIVE')

  // An exit that the exchange does not fill waits until a person cancels it.
  await brokerDoes('hold')
  await openPage('Orders')
  masterTrades(12, 'sell', 65)
  const waiting = await waitFor('the order on its way', async () => (await rows('Orders on their way'))[0])
  assert.match(waiting.slice(1, 3).join(' '), /^Meera Iyer\s+Mirrors the master SELL\s+65 NIFTY .*\s+Exit, NSE F&O, /)
  await waitFor('its number at the broker', async () => /In the market\s.*at the broker/s.test((await rows('Orders on their way'))[0]?.[4]))
  await picture('Orders-LIVE')
  await browser.click("//button[starts-with(@aria-label, 'Cancel Meera Iyer: sell 65')]")
  await see('Cancel this order?')
  await picture('Cancel')
  await press('Cancel the order')
  await waitFor('no order on its way', async () => (await rows('Orders on their way')).length === 0)
  await waitFor('the exit left open', async () => (await rows('What each client received'))[0]?.[2]?.includes('Left open'))

  await press('Kill switch')
  await see('Press the kill switch?')
  await picture('Kill-switch')
  await press('Stop everything now')
  await see('The kill switch is on')
  await see('Mirroring is stopped')

  // A Close that a person confirms goes out all the same.
  await brokerDoes('fill')
  await openPage('Positions')
  await waitFor('Close', () => browser.click(`//button[starts-with(@aria-label, 'Close ${listedContract.name}') and contains(@aria-label, 'of Meera Iyer')]`).then(() => true))
  await see('The positions were read again at')
  await picture('Close-LIVE')
  await press('Send real order')
  await waitFor('nothing held', async () => (await rows('Compared with the master')).find(([name]) => name.startsWith(listedContract.name))?.slice(1, 3).join(' | ').endsWith('| 0'))
  await picture('Positions-LIVE')

  await press('Release')
  await press('Release it')
  await waitFor('the released kill switch', async () => !(await pageText()).includes('The kill switch is on'))

  // The report of LIVE stands beside the one of TEST.
  await openPage('Reports')
  await press('Make it now')
  await see(`Made by ${ADMIN.name} at`)
  assert.equal(readdirSync(join(dataDir, 'reports')).filter((name) => name.includes('LIVE')).length, 1)
  await picture('Report-LIVE')

  await openPage('Settings')
  await press('Switch to TEST')
  await press('Switch to TEST now')
  await see('Orders are pretend. Nothing goes to the broker.')
})

test('a master that is one XTS account is read from the broker, and gives the same trades as the files', async (t) => {
  if (!listedContract) return t.skip('XTS has no list of today yet')
  await openPage('Instruments')
  await browser.clear("//input[@aria-label='Find a contract']")
  await browser.type("//input[@aria-label='Find a contract']", 'banknifty fut')
  const listed = await waitFor('the found contract', async () => (await rows('Contracts')).find(([name]) => /^BANKNIFTY .* FUT$/.test(name)))
  const [name, id] = [listed[0], listed[6].replaceAll(',', '')]
  await xts.type(`hold TC0112 ${id} NRML -60 5841200`)
  const bought = (await xts.type(`fill TC0112 ${id} NRML 90 5841200`)).replace('Trade ', '')

  await openPage('Master source')
  await press('Add a master')
  await fill('Name', 'Futures desk')
  await press('Add master')
  await see('No trade files yet')
  await press('Set up an XTS account')
  await fill('Account code of the master', 'TC0101')
  await press('Test read')
  // Beside the account code: a client is never a master.
  await see('TC0101 is the client Meera Iyer. A client cannot be the master.')
  await picture('Account-refused')
  await fill('Account code of the master', 'TC0112')
  await press('Test read')
  await see('1 trade of TC0112 today')
  assert.deepEqual((await rows('What TC0112 would hold'))[0], [name, 'NRML', '−60', '90', '0', '+30'])
  await picture('Account-test-read')
  await press('Save and start reading')
  const held = (wanted) => waitFor(`the position ${wanted}`, async () => (await rows('Positions of the master')).some((row) => row[0] === name && JSON.stringify(row.slice(3, 7)) === JSON.stringify(wanted)))
  await held(['−60', '90', '0', '+30'])
  await see('Earlier positions: same as at the broker')
  await see('Reading')
  await picture('Account')

  // A new trade is on the page soon after the broker lists it.
  const sold = (await xts.type(`fill TC0112 ${id} NRML -30 5842500`)).replace('Trade ', '')
  await held(['−60', '90', '30', '0'])

  // The dealer software writes the same two trades; one is taken back at the broker.
  const [day, month, year] = listed[2].split(' ')
  const future = { symbol: 'BANKNIFTY', expiry: `${day.padStart(2, '0')}${month.toUpperCase()}${year}`, strike: '0', type: 'XX', id }
  const at = (number, side, units, price) => trade({ number, side, units, price, account: 'TC0112', contract: future })
  appendFileSync(join(tradeFolder, 'NSEFO', ist().name), at(bought, 'buy', 90, '58412.00') + at(sold, 'sell', 30, '58425.00'))
  await press('Compare with the files')
  await press('Compare')
  await see('All 2 trades are the same in both')
  await picture('Account-and-files')
  await press('Close')
  await xts.type(`take-back ${sold}`)
  await see('XTS no longer lists 1 trade that was counted')
  await picture('Account-trade-missing')
  await press('Compare')
  const answers = await browser.script('return [...document.querySelector(`select[aria-label="${arguments[0]}"]`).options].map((o) => o.innerText)', [`Use for ${name} NRML`])
  assert.deepEqual(answers, ['Taken back: +30', 'Still counts: 0'])
  await picture('Account-decide')
  await press('Use this')
  await held(['−60', '90', '0', '+30'])

  hasAccountMaster = true

  // A log in that a person ended stays out until a person presses.
  await openPage('Accounts')
  await press('Log out')
  await openPage('Master source')
  await waitFor('the account', () => browser.click("//*[@aria-label='Masters']//button[contains(., 'Futures desk')]").then(() => true))
  await see('Office dealer is logged out since')
  await picture('Account-logged-out')
  await press('Log in')
  await waitFor('the account read again', async () => !(await pageText()).includes('is logged out since'))
  await held(['−60', '90', '0', '+30'])
})

test('five wrong passwords lock the user, and an admin unlocks', async () => {
  await logOut()
  await logIn(USER.id, 'not the password')
  await see('4 tries left')
  for (let i = 0; i < 4; i++) await tryAgain(USER.id, 'not the password')
  await see(/Locked until \d\d:\d\d IST/)
  // Another person can still log in.
  await logIn(ADMIN.id, ADMIN.password)
  await openPage('Users')
  await waitFor('the locked user', async () => (await rows('Users')).some(([id, , , state]) => id === USER.id && state.startsWith('Locked until')))
  await browser.click(`//button[@aria-label='Unlock ${USER.id}']`)
  await waitFor('the unlocked user', async () => (await rows('Users')).some(([id, , , state]) => id === USER.id && state === 'On'))
  await logOut()
})

/** Another try: the answer to the last one must be there first, so no press is lost. */
async function tryAgain(id, password) {
  await waitFor('an empty password field', () => browser.script("return document.querySelector('input[type=password]').value === ''"))
  await logIn(id, password)
  await waitFor('the answer', () => browser.script("return document.querySelector('input[type=password]').value === ''"))
}

test('the user chooses an own password at the first log in, and does not see Users', async () => {
  await logIn(USER.id, USER.first)
  await see('Choose your own password')
  await fill('Password from the admin', USER.first)
  await fill('New password', USER.own)
  await fill('New password again', USER.own)
  await press('Save and open the app')
  // The admin left Users open; everyone starts on the Dashboard.
  await see('Result today')
  const pages = await browser.script("return [...document.querySelectorAll('nav a')].map((a) => a.innerText.trim().split('\\n')[0])")
  assert.deepEqual(pages, ['Dashboard', 'Positions', 'Orders', 'Risk', 'Reports', 'Logs and actions', 'Accounts', 'Master source', 'Market Data', 'Instruments', 'Settings'])

  const buttonsOn = async () => browser.script("return [...document.querySelectorAll('main button')].map((b) => b.innerText.trim()).filter(Boolean)")
  await openPage('Accounts')
  await waitFor('the client', async () => (await rows('Clients of Dealer')).length === 1)
  assert.deepEqual(await buttonsOn(), ['Log in all', 'Log out all', 'Log out', 'Save list'], 'daily work may log in and out and save the list, and set nothing up')

  await openPage('Master source')
  await see('XTS files · account TESTM1')
  const buttons = await buttonsOn()
  assert.ok(buttons.includes('Test read'), 'daily work may test read')
  assert.ok(!buttons.includes('Change') && !buttons.includes('Change master') && !buttons.includes('Add a master'), 'daily work may not set up')
})

test('every action is in the records, and no password is anywhere', async () => {
  await openPage('Logs and actions')
  await waitFor('the Actions tab', () => browser.click("//*[@role='tab'][normalize-space()='Actions']").then(() => true))
  const actions = await waitFor('the actions', async () => {
    const all = await rows('Actions')
    return all.length > 0 ? all : null
  })
  const did = actions.map(([, who, , action, , result]) => `${who}: ${action}: ${result}`)
  for (const wanted of [
    `${PRODUCT}: Started: Done`,
    `${ADMIN.id}: Created the first admin: Done`,
    `${ADMIN.id}: Added a user: Done`,
    `${ADMIN.id}: Delete refused: Refused`,
    `${ADMIN.id}: Test read of master files: Done`,
    `${ADMIN.id}: Added a master: Done`,
    `${ADMIN.id}: Set up master files: Done`,
    `${ADMIN.id}: Marked a line as seen: Done`,
    `${PRODUCT}: A master file was written again: Done`,
    `${ADMIN.id}: Decided about a file written again: Done`,
    `${ADMIN.id}: Test of an XTS log in failed: Refused`,
    `${ADMIN.id}: Added an XTS log in: Done`,
    `${ADMIN.id}: Added a client: Done`,
    `${ADMIN.id}: Switched on a client: Done`,
    `${ADMIN.id}: Changed the Market Data log in: Done`,
    ...(listedContract ? ['Started mirroring', 'Paused mirroring', 'Resumed mirroring', 'Stopped mirroring'].map((what) => `${ADMIN.id}: ${what}: Done`) : []),
    ...(listedContract ? ['Corrected a position of a client', 'Closed a position of a client'].map((what) => `${ADMIN.id}: ${what}: Done`) : []),
    ...(listedContract ? ['Switched between TEST and LIVE', 'Cancelled an order', 'Pressed the kill switch', 'Released the kill switch'].map((what) => `${ADMIN.id}: ${what}: Done`) : []),
    `${ADMIN.id}: Changed the limits of a client: Done`,
    `${ADMIN.id}: Changed the rules of mirroring: Done`,
    ...(hasAccountMaster
      ? [
          `${ADMIN.id}: Set up a master account: Done`,
          `${ADMIN.id}: Test read of a master account: Done`,
          `${ADMIN.id}: Compared a master account with the files: Done`,
          `${ADMIN.id}: Decided about positions of the master: Done`,
          `${PRODUCT}: A trade of the master is missing at the broker: Done`,
        ]
      : []),
    `${ADMIN.id}: Made the end-of-day report: Done`,
    `${ADMIN.id}: Made a backup: Done`,
    `${USER.id}: Log in refused: Refused`,
    `${ADMIN.id}: Unlocked a user: Done`,
    `${USER.id}: Chose an own password: Done`,
    `${ADMIN.id}: Logged out: Done`,
  ]) {
    assert.ok(did.includes(wanted), `“${wanted}” in ${JSON.stringify(did)}`)
  }
  await browser.type("//input[@aria-label='Find an action']", 'unlocked')
  await waitFor('the found action', async () => (await rows('Actions')).length === 1)

  await waitFor('the App log tab', () => browser.click("//*[@role='tab'][normalize-space()='App log']").then(() => true))
  await waitFor('the lines of the log', async () => (await rows('App log')).some(([, , message]) => message.includes('login.refused')))

  const logs = join(dataDir, 'logs')
  const written = readdirSync(logs, { withFileTypes: true, recursive: true })
    .filter((entry) => entry.isFile())
    .map((entry) => readFileSync(join(entry.parentPath, entry.name), 'utf8'))
    .join('\n')
  assert.match(written, /login\.done/)
  const keys = [broker.dealer, broker.prices].flatMap(({ key, secret }) => [key, secret])
  for (const secret of [ADMIN.password, USER.first, USER.own, process.env.APP_DB_PASSWORD, ...keys]) assert.ok(!written.includes(secret))
})

/** Starts the app once more, as a person who presses its icon again; it must end by itself. */
async function startAgain(...args) {
  const second = spawn(APP, args, { env: { ...process.env, APP_DATA_DIR: dataDir }, stdio: 'ignore' })
  const ended = await Promise.race([new Promise((done) => second.once('exit', () => done(true))), sleep(WAIT_MS)])
  if (!ended) second.kill()
  assert.ok(ended, 'the second copy ends by itself')
}

test('a second start shows the running window and ends', async () => {
  await startAgain()
  await waitFor('the line of the second start', async () => {
    const [file] = readdirSync(join(dataDir, 'logs')).filter((name) => name.endsWith('.log'))
    return readFileSync(join(dataDir, 'logs', file), 'utf8').includes('app.second_start')
  })
  await see('Logs and actions')
})

test('log out', logOut)

/** The office PC of the test: a second window with a data folder, a database and a key store of its own. */
let officePc = null
const OFFICE_PC = 'Dealing desk 2'
/** Windows runs one copy of the app for each person, whatever its data folder is. */
const twoWindows = { skip: process.platform === 'win32' && 'two copies of the app cannot run beside each other on one Windows PC' }

/** The cable between the two PCs: while it is `cut`, nothing arrives, and nobody is told. */
async function layCable(toPort) {
  const [ends, port] = [new Set(), await freePort()]
  let isCut = false
  const server = createServer((near) => {
    const far = connect(toPort, '127.0.0.1')
    for (const end of [near, far]) {
      ends.add(end)
      end.on('error', () => {})
      end.on('close', () => ends.delete(end))
    }
    near.on('close', () => far.destroy())
    far.on('close', () => near.destroy())
    if (isCut) return
    near.pipe(far)
    far.pipe(near)
  })
  await new Promise((done) => server.listen(port, '127.0.0.1', done))
  const drop = () => ends.forEach((end) => end.destroy())
  return {
    port,
    cut() {
      isCut = true
      ends.forEach((end) => end.unpipe().pause())
    },
    mend() {
      isCut = false
      drop()
    },
    end() {
      server.close()
      drop()
    },
  }
}

async function openOfficePc() {
  officePc = { database: devtool('test-db', 'create'), dataDir: mkdtempSync(join(tmpdir(), 'app-e2e-office-')) }
  writeFileSync(join(officePc.dataDir, 'settings.toml'), readFileSync(join(dataDir, 'settings.toml'), 'utf8').replace(database, officePc.database))
  const [port, nativePort] = [await freePort(), await freePort()]
  // One session runs one copy of the app, so the second one gets a session of its own.
  officePc.driver = spawn('dbus-run-session', ['--', 'tauri-driver', '--port', String(port), '--native-port', String(nativePort)], {
    env: { ...process.env, APP_DATA_DIR: officePc.dataDir },
    stdio: ['ignore', 'ignore', 'inherit'],
    detached: true,
  })
  officePc.browser = webdriver(port)
  await waitFor('the tauri-driver of the office PC', () => officePc.browser.ready())
  await officePc.browser.start(APP)
}
async function closeOfficePc() {
  if (!officePc) return
  await officePc.browser?.stop()
  if (officePc.driver?.pid) endWithChildren(officePc.driver.pid)
  officePc.cable?.end()
  devtool('test-db', 'drop', officePc.database)
  rmSync(officePc.dataDir, { recursive: true, force: true })
  officePc = null
}
/** Does something in the window of the office PC. Everything outside of it is at the main PC. */
async function atOffice(what) {
  const main = browser
  browser = officePc.browser
  try {
    return await what()
  } finally {
    browser = main
  }
}
/** The newest actions as the page shows them: who, on which PC, what. */
async function newestActions(words) {
  await openPage('Logs and actions')
  await waitFor('the Actions tab', () => browser.click("//*[@role='tab'][normalize-space()='Actions']").then(() => true))
  return waitFor(`the action “${words}”`, async () => {
    const found = (await rows('Actions')).map(([, who, pc, action]) => `${who}, ${pc}: ${action}`)
    return found.some((row) => row.endsWith(words)) ? found : null
  })
}

test('an admin lets an office PC in with a code, and a person logs in there', twoWindows, async () => {
  await logIn(ADMIN.id, ADMIN.password)
  await openSettings('Office PCs')
  await see('Off: only this main PC')
  await opens("//*[@role='switch'][@aria-label='Let office PCs in']", 'Office PCs are let in')
  const port = await freePort()
  await fill('Port', String(port))
  await press('Save port')
  await waitFor('the saved port', () => browser.script("return [...document.querySelectorAll('button')].some((b) => b.innerText.trim() === 'Save port' && b.disabled)"))
  await press('Add an office PC')
  await fill('Name of the PC', OFFICE_PC)
  await press('Make a code')
  const code = await waitFor('the code', () => browser.script("return document.querySelector('[aria-label=\"Connection code\"]')?.innerText.trim()"))
  await picture('Office-code')

  await openOfficePc()
  officePc.cable = await layCable(port)
  await atOffice(async () => {
    await see('Create the first admin')
    await press('This is an office PC')
    await fill('Main PC', `127.0.0.1:${officePc.cable.port}`)
    await fill('Connection code', `${code.slice(0, -4)}0000`)
    await press('Connect this PC')
    await see('The code is not right. Read it again on the main PC.')
    await picture('Office-connect-refused')
    await fill('Connection code', code.toLowerCase())
    await press('Connect this PC')
    await see('Forgot your password?')
    await see(`${OFFICE_PC}, office PC of `)
    await picture('Office-log-in')
  })
  await see(`${OFFICE_PC} is connected`)
  await picture('Office-connected')
  await press('Done')

  await atOffice(async () => {
    await logIn(USER.id, USER.own)
    await see('Result today')
    await openSettings('Office PCs')
    await see('This is changed at the main PC')
    await picture('Office-settings')
  })
  await waitFor('who is logged in there', async () => (await rows('Office PCs'))[0]?.slice(0, 3).join(' | ') === `${OFFICE_PC} | Connected | ${USER.id}`)
  await picture('Office-list')
})

test('two people work at once, and every press is saved under the right name and PC', twoWindows, async () => {
  await atOffice(async () => {
    await press('Kill switch')
    await press('Stop everything now')
    await see('The kill switch is on')
  })
  // The other PC shows it by itself.
  await see('The kill switch is on')
  await press('Release')
  await press('Release it')
  await atOffice(() => waitFor('the released kill switch', async () => !(await pageText()).includes('The kill switch is on')))

  const wanted = [`${USER.id}, ${OFFICE_PC}: Pressed the kill switch`, `${ADMIN.id}, main PC: Released the kill switch`, `${USER.id}, ${OFFICE_PC}: Logged in`]
  const [atMain, there] = [await newestActions('Released the kill switch'), await atOffice(() => newestActions('Released the kill switch'))]
  for (const row of wanted) assert.ok(atMain.includes(row) && there.includes(row), `“${row}” in ${JSON.stringify(atMain)} and ${JSON.stringify(there)}`)
  await atOffice(() => picture('Office-actions'))
})

test('without a connection an office PC says so within 25 seconds, and goes on when it is back', twoWindows, async () => {
  await atOffice(async () => {
    await browser.type("//input[@aria-label='Find an action']", 'kill switch')
    await waitFor('the found actions', async () => (await rows('Actions')).every(([, , , action]) => action.includes('kill switch')))
  })
  officePc.cable.cut()
  const since = Date.now()
  await atOffice(async () => {
    await see('What you see may be old')
    assert.ok(Date.now() - since < 25_000, `said after ${Date.now() - since} ms`)
    assert.equal(await browser.script('return document.activeElement.tagName'), 'DIALOG', 'who goes on typing does not type into the address')
    await picture('Office-no-connection')
  })
  await openSettings('Office PCs')
  await waitFor('the PC that is away', async () => (await rows('Office PCs'))[0]?.[1] === 'Not connected')

  officePc.cable.mend()
  await atOffice(async () => {
    await waitFor('the connection', async () => !(await pageText()).includes('What you see may be old'))
    assert.equal(await browser.value("//input[@aria-label='Find an action']"), 'kill switch', 'what was typed is still there')
    await waitFor('the field that had the focus', () => browser.script("return document.activeElement.getAttribute('aria-label') === 'Find an action'"))
    await openPage('Dashboard')
    await see('Result today')
  })
})

test('a removed office PC is out at once, and can become a PC of its own again', twoWindows, async () => {
  await waitFor('the PC that is back', async () => (await rows('Office PCs'))[0]?.[1] === 'Connected')
  await opens(`//button[@aria-label='Remove ${OFFICE_PC}']`, `Remove ${OFFICE_PC}?`)
  await waitFor('the removal', () => browser.click(`//*[@role='alertdialog' or @role='dialog']${button('Remove')}`).then(() => true))
  await see('No office PC yet')
  await atOffice(async () => {
    await see('This PC is not let in')
    await see('This PC is not let in any more.')
    await picture('Office-removed')
    await press('Use this PC without the main PC')
    await press('Forget the main PC')
    await see('Create the first admin')
  })
  await closeOfficePc()
  await opens("//*[@role='switch'][@aria-label='Let office PCs in']", 'Let office PCs in no more?')
  await press('Switch off')
  await see('Off: only this main PC')
  await logOut()
})

test('the Start menu entry resets the password of an admin, which works once', async () => {
  await startAgain('--reset-admin-password')
  await see('Reset an admin password')
  await fill('New password', ADMIN.reset)
  await fill('New password again', ADMIN.reset)
  await press('Reset the password')
  await logIn(ADMIN.id, ADMIN.reset)
  await see('Choose your own password')
})

test('a restore brings back the app as it was at the backup, with the passwords of that time', async () => {
  const later = 'E2e-after-restore-5'
  await fill('Password from the admin', ADMIN.reset)
  await fill('New password', later)
  await fill('New password again', later)
  await press('Save and open the app')
  await openPage('Users')
  const own = async () => (await rows('Users')).find(([id]) => id === USER.id)
  assert.notEqual((await waitFor('the user', own))[4], 'Never', 'this person logged in after the backup')

  await openSettings('Backup')
  await waitFor('the backup', async () => (await backups()).length > 0)
  await opens("(//button[starts-with(@aria-label, 'Restore the backup of')])[1]", 'The state of now is backed up first')
  await picture('Restore')
  await fill('Your own password', 'not the password')
  await press('Restore this backup')
  await see('This is not your password now. 4 tries left.')
  await fill('Your own password', later)
  await press('Restore this backup')

  await logIn(ADMIN.id, ADMIN.password)
  await see('Mirroring is stopped')
  await openPage('Users')
  assert.equal((await waitFor('the user', own))[4], 'Never', 'the state of the backup')
  await openSettings('Backup')
  await waitFor('the backup of the state before', async () => (await backups()).length > 1)
  await picture('After-restore')
  // No key is in a backup. Those of this test were only in memory, so it is as on another PC: a person types them again.
  await openPage('Accounts')
  await see('The key is not in the key store of the main PC.')
})
