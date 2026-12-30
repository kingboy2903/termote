import { describe, expect, it } from 'vitest'
import { percentLabel, usageLevel } from './usage-format'

describe('usageLevel', () => {
  it.each([
    [0, 'normal'],
    [69.9, 'normal'],
    [70, 'warning'],
    [89.9, 'warning'],
    [90, 'danger'],
    [100, 'danger'],
  ])('%d%% is %s', (pct, level) => {
    expect(usageLevel(pct)).toBe(level)
  })
})

describe('percentLabel', () => {
  it('rounds, and marks an assumed share', () => {
    expect(percentLabel(15.5)).toBe('16%')
    expect(percentLabel(72.4, true)).toBe('72%')
    expect(percentLabel(72.4, false)).toBe('~72%')
  })
})
