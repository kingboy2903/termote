import { describe, expect, it } from 'vitest'
import { DEFAULT_CHAT_LAYOUT, resolveChatLayout } from './chat-layout'

describe('resolveChatLayout', () => {
  it('keeps a known layout', () => {
    expect(resolveChatLayout('classic')).toBe('classic')
    expect(resolveChatLayout('cards')).toBe('cards')
    expect(resolveChatLayout('bubbles')).toBe('bubbles')
  })

  it('falls back to the default for anything else', () => {
    expect(DEFAULT_CHAT_LAYOUT).toBe('bubbles')
    expect(resolveChatLayout('timeline')).toBe('bubbles')
    expect(resolveChatLayout(undefined)).toBe('bubbles')
  })
})
