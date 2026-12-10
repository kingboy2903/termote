// The interface size of the desktop app (Settings → Appearance): the zoom of
// its window, as a browser's Ctrl+- and Ctrl+= would set it. The app's Go
// side takes only these (ZoomPercents in desktop/internal/core/zoom.go); a
// browser keeps its own zoom keys, so the setting shows in the app only.

import { isDesktop } from './desktop'

export const UI_SCALES = [75, 80, 90, 100, 110, 125] as const
export type UiScale = (typeof UI_SCALES)[number]
export const DEFAULT_UI_SCALE: UiScale = 100
export const ZOOM_PATH = '/desktop/zoom'

export function resolveUiScale(value: unknown): UiScale {
  return UI_SCALES.find((s) => s === value) ?? DEFAULT_UI_SCALE
}

// Asks the app to zoom this window; a failure is dropped (the page stays at
// the size it has), and a browser does nothing.
export function applyUiScale(percent: UiScale): void {
  if (!isDesktop()) return
  fetch(ZOOM_PATH, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ percent: resolveUiScale(percent) }),
  }).catch(() => {})
}
