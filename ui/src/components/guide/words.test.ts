import { describe, expect, it } from 'vitest'
import type { GuideStep, StepId } from '@/lib/engine/guide'
import { nextStep, progressWords, STEP } from './words'

const step = (id: StepId, is_done: boolean): GuideStep => ({ id, is_done, can_be_left_out: id === 'users', words: '', needs_first: null })

describe('the set-up guide', () => {
  it('goes on at the first step that is needed and open', () => {
    const steps = [step('users', false), step('master', true), step('log_in', false), step('clients', false)]
    expect(nextStep(steps)?.id).toBe('log_in')
    expect(progressWords(steps)).toBe('1 of 4 steps are done')
  })

  it('shows the last step when only the users are left out', () => {
    expect(nextStep([step('users', false), step('master', true), step('start', true)])?.id).toBe('start')
  })

  it('rule 5: says nothing about LIVE', () => {
    expect(JSON.stringify(STEP)).not.toMatch(/\blive\b(?! prices)/i)
  })
})
