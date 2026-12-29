import { useSyncExternalStore } from 'react'
import {
  fetchOverview,
  type OverviewAccount,
  type OverviewPane,
} from './use-mux-api'

// Every agent's summary (/api/mux/overview), polled while the overview is
// shown and the page is visible: one read for every card, shared by every
// reader of the store. While only the plan limits chip reads it (the overview
// is closed), the reads ask for the accounts alone.

export const OVERVIEW_POLL = 5000

// The poll's period: the session list's (Settings), set by the readers.
let period = OVERVIEW_POLL
// A read for the panes is wanted once the one under way ends
let again = false

export interface OverviewState {
  // By pane id, as the last read of the panes gave them
  panes: ReadonlyMap<string, OverviewPane>
  // The rate limits of every account: the Codex ones the panes use, the
  // Claude ones their status lines report
  accounts: readonly OverviewAccount[]
  // The panes were read
  loaded: boolean
  // The last read failed; the panes are the last ones read
  error: boolean
}

const INITIAL: OverviewState = {
  panes: new Map(),
  accounts: [],
  loaded: false,
  error: false,
}

let state = INITIAL
const listeners = new Set<() => void>()
// The readers that show the panes; the others need the accounts alone
let paneReaders = 0
let timer: ReturnType<typeof setTimeout> | undefined
let reading = false

function emit() {
  for (const fn of listeners) fn()
}

function schedule() {
  clearTimeout(timer)
  timer = listeners.size ? setTimeout(read, period) : undefined
}

async function read() {
  // A hidden page reads nothing; it reads again once shown.
  if (reading || document.hidden) return
  reading = true
  const withPanes = paneReaders > 0
  try {
    const o = await fetchOverview(undefined, !withPanes)
    state = {
      // Without them the panes held stay, whatever the server sent (one from
      // before accounts-only reads sends them all)
      panes: withPanes
        ? new Map(o.panes.map((p) => [p.paneId, p]))
        : state.panes,
      accounts: o.accounts ?? [],
      loaded: withPanes || state.loaded,
      error: false,
    }
  } catch {
    state = { ...state, error: true }
  }
  // The reads that ride on this one (the job ledger): one timer for all
  await Promise.all([...followers].map((fn) => fn()))
  reading = false
  emit()
  const more = again && listeners.size > 0
  again = false
  if (more) void read()
  else schedule()
}

// Reads now rather than a period away, after the read under way.
function readNow() {
  if (reading) again = true
  else void read()
}

// Reads run right after each overview read, while it polls. Each handles
// its own failure: it never rejects.
const followers = new Set<() => Promise<void>>()

// Runs read after every overview read until the returned function is
// called; at once too when the overview polls and no read is under way
// (the next one would be a period away).
export function followOverview(read: () => Promise<void>): () => void {
  followers.add(read)
  if (listeners.size > 0 && !reading) void read()
  return () => {
    followers.delete(read)
  }
}

function onVisibility() {
  if (!document.hidden) void read()
}

function subscribe(fn: () => void) {
  listeners.add(fn)
  if (listeners.size === 1) {
    document.addEventListener('visibilitychange', onVisibility)
    void read()
  }
  return () => {
    listeners.delete(fn)
    if (listeners.size === 0) {
      clearTimeout(timer)
      timer = undefined
      document.removeEventListener('visibilitychange', onVisibility)
    }
  }
}

function subscribePanes(fn: () => void) {
  paneReaders++
  // The accounts alone were polled until now: read the panes at once, once
  // the followers mounted with this reader have run between two reads
  if (paneReaders === 1 && listeners.size > 0)
    queueMicrotask(() => {
      if (paneReaders > 0) readNow()
    })
  const stop = subscribe(fn)
  return () => {
    paneReaders--
    stop()
  }
}

const get = () => state

function useOverview(sub: typeof subscribe, interval: number): OverviewState {
  period = interval > 0 ? interval : OVERVIEW_POLL
  return useSyncExternalStore(sub, get)
}

// Everything: the panes and the accounts.
export function useAgentOverview(interval = OVERVIEW_POLL): OverviewState {
  return useOverview(subscribePanes, interval)
}

// The plan limits' accounts alone: the panes are read only while someone
// else reads them, and both then share those reads.
export function useOverviewAccounts(
  interval = OVERVIEW_POLL,
): Pick<OverviewState, 'accounts'> {
  return useOverview(subscribe, interval)
}

// Forgets what was read (tests).
export function resetAgentOverview() {
  clearTimeout(timer)
  timer = undefined
  state = INITIAL
  reading = false
  period = OVERVIEW_POLL
  again = false
  followers.clear()
}
