import { describe, expect, it } from 'vitest'
import { DEFAULT_CHAT_LAYOUT, resolveChatLayout } from './chat-layout'

describe('resolveChatLayout', () => {
  it('keeps a known layout', () => {
    expect(resolveChatLayout('classic')).toBe('classic')
    expect(resolveChatLayout('cards')).toBe('cards')
  })

  it('falls back to the default for anything else', () => {
    expect(DEFAULT_CHAT_LAYOUT).toBe('cards')
    expect(resolveChatLayout('bubbles')).toBe('cards')
    expect(resolveChatLayout(undefined)).toBe('cards')
  })
})
