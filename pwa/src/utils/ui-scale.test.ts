import { afterEach, describe, expect, it, vi } from 'vitest'
import { applyUiScale, resolveUiScale, ZOOM_PATH } from './ui-scale'

afterEach(() => {
  vi.unstubAllEnvs()
  vi.unstubAllGlobals()
})

describe('resolveUiScale', () => {
  it('keeps a size the app offers, else 100', () => {
    expect(resolveUiScale(90)).toBe(90)
    expect(resolveUiScale(125)).toBe(125)
    expect(resolveUiScale(95)).toBe(100)
    expect(resolveUiScale('90')).toBe(100)
    expect(resolveUiScale(undefined)).toBe(100)
  })
})

describe('applyUiScale', () => {
  it('asks the desktop app to zoom this window', () => {
    vi.stubEnv('MODE', 'desktop')
    const fetch = vi.fn().mockResolvedValue(new Response(null, { status: 204 }))
    vi.stubGlobal('fetch', fetch)
    applyUiScale(80)
    expect(fetch).toHaveBeenCalledWith(ZOOM_PATH, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: '{"percent":80}',
    })
  })

  it('does nothing in a browser', () => {
    const fetch = vi.fn()
    vi.stubGlobal('fetch', fetch)
    applyUiScale(80)
    expect(fetch).not.toHaveBeenCalled()
  })
})
