// How a share reads: an agent's context on its card, the host's meters.

export type UsageLevel = 'normal' | 'warning' | 'danger'

// Under 70% nothing to say; from 90% the agent is about to run out.
export function usageLevel(percent: number): UsageLevel {
  if (percent >= 90) return 'danger'
  if (percent >= 70) return 'warning'
  return 'normal'
}

// "72%", or "~72%" when the window it is a share of is assumed.
export function percentLabel(percent: number, exact = true): string {
  return `${exact ? '' : '~'}${Math.round(percent)}%`
}
