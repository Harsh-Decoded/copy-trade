import { describe, expect, it } from 'vitest'
import { brand } from '../brand'
import type { ActionRow, UserView } from './types'
import { actionSentence, initials, isLocked, userState, whoWords, xtsLight } from './words'

const row = (over: Partial<ActionRow>): ActionRow => ({
  action_id: 1,
  at: '2026-12-28T05:20:31.204Z',
  actor: 'person',
  user_id: 'asha',
  name: 'Asha Mehta',
  right: 'everything',
  pc: 'MAIN',
  action: 'user_changed',
  title: 'Changed a user',
  done: true,
  reason: null,
  subject: 'vikram',
  details: '',
  before: null,
  after: null,
  trace_id: '0',
  ...over,
})

const user = (over: Partial<UserView>): UserView => ({
  user_id: 'vikram',
  name: 'Vikram Shah',
  right: 'daily_work',
  state: 'on',
  locked_until: null,
  must_change: false,
  last_login_at: null,
  version: 1,
  ...over,
})

describe('the sentence at the bottom', () => {
  it('names the person and the other user', () => {
    expect(actionSentence(row({}))).toBe('Asha Mehta changed the user vikram')
  })
  it('says who is locked, not that a try failed', () => {
    const refused = row({ action: 'log_in', done: false, user_id: 'vikram', title: 'Log in refused' })
    expect(actionSentence({ ...refused, details: 'Wrong password, 5th try. Locked until 10:52' })).toBe(
      'vikram is locked after 5 wrong tries',
    )
    expect(actionSentence({ ...refused, details: 'Wrong password, 2nd try' })).toBe('vikram could not log in')
    expect(actionSentence({ ...refused, user_id: null, actor: 'unknown', details: 'Unknown user ID, 1st try' })).toBe(
      'An unknown user ID could not log in',
    )
  })
  it('uses the engine’s words for a refusal and for an action it does not know', () => {
    expect(actionSentence(row({ done: false, title: 'Delete refused' }))).toBe('Asha Mehta: Delete refused')
    expect(actionSentence(row({ action: 'from_a_later_version', title: 'Paused' }))).toBe('Asha Mehta: Paused')
  })
  it('names the app for its own actions', () => {
    const started = row({ actor: 'system', user_id: null, name: null, action: 'app_started' })
    expect(actionSentence(started)).toBe(`${brand.product} started`)
    expect(whoWords(started)).toBe(brand.product)
  })
  it('names the Windows user of a reset', () => {
    const reset = row({ actor: 'windows_user', user_id: null, name: 'office', action: 'admin_password_reset', subject: 'asha' })
    expect(actionSentence(reset)).toBe('office (Windows) reset the password of asha')
  })
})

describe('the state of a user', () => {
  const until = '2026-12-28T05:22:00Z'
  const before = Date.parse(until) - 1
  it('is locked only until the time has passed', () => {
    const locked = user({ locked_until: until })
    expect(userState(locked, before)).toEqual({ words: 'Locked until 10:52', tone: 'warning' })
    expect(userState(locked, Date.parse(until))).toEqual({ words: 'On', tone: 'ok' })
    expect(isLocked(user({}), before)).toBe(false)
  })
  it('shows switched off before locked', () => {
    expect(userState(user({ state: 'switched_off', locked_until: until }), before).words).toBe('Switched off')
  })
})

it('makes initials from the first and the last name', () => {
  expect(initials('Asha Mehta')).toBe('AM')
  expect(initials('  neha  k  rao ')).toBe('NR')
  expect(initials('Vikram')).toBe('V')
})

it('shows the worse of the log ins and Market Data in the XTS light', () => {
  const part = (light: 'none' | 'ok' | 'warn' | 'bad', words: string) => ({ light: { light, words } })
  expect(xtsLight(undefined, part('ok', 'Connected'))).toEqual({ light: 'none', words: 'not known' })
  expect(xtsLight(part('ok', 'All logged in'), part('bad', 'Stopped'))).toEqual({ light: 'bad', words: 'log ins: All logged in. Market Data: Stopped' })
  expect(xtsLight(part('warn', '1 of 2 logged in'), part('none', 'not set up')).light).toBe('warn')
})
