// The view a pane opens on the first time this device shows it (Settings →
// Appearance): Chat, where a plain shell offers to start an agent and an
// agent's conversation reads as messages, or the terminal. A pane left on a
// view comes back on that one; Chat falls back to the terminal where it is
// not offered.
export const NEW_TAB_VIEWS = ['chat', 'terminal'] as const
export type NewTabView = (typeof NEW_TAB_VIEWS)[number]
export const DEFAULT_NEW_TAB_VIEW: NewTabView = 'chat'

export function resolveNewTabView(value: unknown): NewTabView {
  return NEW_TAB_VIEWS.find((v) => v === value) ?? DEFAULT_NEW_TAB_VIEW
}
