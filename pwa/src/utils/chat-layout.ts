// How the Chat view lays out a conversation: the agent's replies as cards in
// the view's whole width, its tool runs as quiet rows between them and the
// reader's messages as tinted bubbles (cards); the same with each paragraph
// of a reply a bubble of its own and its tables and code apart (bubbles); or
// the timeline of dots down the left across the whole width (classic). Both
// are drawn by chat-cards.css, which reads data-chat-layout on the
// conversation.
export const CHAT_LAYOUTS = ['bubbles', 'cards', 'classic'] as const
export type ChatLayout = (typeof CHAT_LAYOUTS)[number]

export const DEFAULT_CHAT_LAYOUT: ChatLayout = 'bubbles'

// An edited or future config may hold a layout this version does not know.
export function resolveChatLayout(value: unknown): ChatLayout {
  return CHAT_LAYOUTS.find((l) => l === value) ?? DEFAULT_CHAT_LAYOUT
}
