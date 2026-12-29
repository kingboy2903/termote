import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { PlanLimitsStatus } from '../hooks/use-mux-api'

const { mockFetch, mockStatusline } = vi.hoisted(() => ({
  mockFetch: vi.fn(),
  mockStatusline: vi.fn(),
}))
vi.mock('../hooks/use-mux-api', async (orig) => ({
  ...(await orig<typeof import('../hooks/use-mux-api')>()),
  fetchPlanLimits: () => mockFetch(),
  setPlanLimitsStatusline: (...a: unknown[]) => mockStatusline(...a),
}))

import { PlanLimitsError } from '../hooks/use-mux-api'
import { PlanLimitsSection } from './plan-limits-section'

const DEFAULT_DIR = {
  key: 'c',
  agent: 'claude' as const,
  name: '/Users/u/.claude',
}

const status = (
  over: Partial<PlanLimitsStatus> = {},
  statusline: Partial<PlanLimitsStatus['statusline']> = {},
): PlanLimitsStatus => ({
  os: 'darwin',
  full: true,
  ...over,
  statusline: {
    available: true,
    default: DEFAULT_DIR,
    installed: [],
    pendingDirs: [],
    ...statusline,
  },
})

beforeEach(() => {
  HTMLDialogElement.prototype.showModal = vi.fn(function (
    this: HTMLDialogElement,
  ) {
    this.setAttribute('open', '')
  })
  HTMLDialogElement.prototype.close = vi.fn(function (this: HTMLDialogElement) {
    this.removeAttribute('open')
  })
})
afterEach(() => {
  cleanup()
  vi.clearAllMocks()
})

const SWITCH = "Read Claude's limits from its status line"
const statuslineSwitch = () => screen.getByRole('switch', { name: SWITCH })

// Waits for the section to load, then flips the switch
async function clickSwitch() {
  const sw = await screen.findByRole('switch', { name: SWITCH })
  await act(async () => fireEvent.click(sw))
}

describe('PlanLimitsSection', () => {
  it('offers no switch to read the sign-ins, nor any of an older server', async () => {
    mockFetch.mockResolvedValue({
      ...status(),
      consent: { available: true, enabled: true, pendingDirs: [], dirs: [] },
    })
    render(<PlanLimitsSection />)
    await screen.findByRole('switch', { name: SWITCH })
    expect(screen.getAllByRole('switch')).toHaveLength(1)
    expect(screen.queryByText(/sign-in tokens/)).toBeNull()
  })

  it('leaves a view-only device the switch as it is', async () => {
    mockFetch.mockResolvedValue(status({ full: false }))
    render(<PlanLimitsSection />)
    expect(await screen.findByRole('switch', { name: SWITCH })).toBeDisabled()
    expect(
      screen.getByText(/Only a device with full access/),
    ).toBeInTheDocument()
  })

  it('asks before changing settings.json, and says where it left a changed status line', async () => {
    mockFetch.mockResolvedValue(status())
    mockStatusline.mockResolvedValue([
      { key: 'c', name: '/Users/u/.claude', outcome: 'installed' },
    ])
    render(<PlanLimitsSection />)
    await clickSwitch()
    expect(screen.getByRole('dialog')).toHaveTextContent('/Users/u/.claude')
    expect(screen.getByRole('dialog')).toHaveTextContent(
      'settings.json.termote-bak',
    )
    await act(async () =>
      fireEvent.click(
        screen.getByRole('button', { name: 'Change settings.json' }),
      ),
    )
    expect(mockStatusline).toHaveBeenCalledWith(true, [])

    mockFetch.mockResolvedValue(
      status({}, { installed: [{ key: 'c', agent: 'claude' }] }),
    )
    mockStatusline.mockResolvedValue([
      { key: 'c', name: '/Users/u/.claude', outcome: 'changed' },
    ])
    cleanup()
    render(<PlanLimitsSection />)
    await clickSwitch()
    expect(mockStatusline).toHaveBeenLastCalledWith(false, [])
    expect(await screen.findByRole('status')).toHaveTextContent(
      'Not put back in /Users/u/.claude',
    )
  })

  it('shows the last status line report', async () => {
    mockFetch.mockResolvedValue(
      status(
        {},
        {
          installed: [{ key: 'c', agent: 'claude' }],
          lastAt: new Date(Date.now() - 120_000).toISOString(),
        },
      ),
    )
    render(<PlanLimitsSection />)
    expect(await screen.findByText(/Last report 2 min ago/)).toBeInTheDocument()
  })

  it("sets the status line in a pane's dir only once it is confirmed", async () => {
    const pane = { key: 'p', agent: 'claude' as const, name: '/work/.claude' }
    mockFetch.mockResolvedValue(
      status(
        {},
        { installed: [{ key: 'c', agent: 'claude' }], pendingDirs: [pane] },
      ),
    )
    mockStatusline.mockResolvedValue([
      { key: 'p', name: '/work/.claude', outcome: 'installed' },
    ])
    render(<PlanLimitsSection />)
    expect(await screen.findByTestId('plan-limits-pending')).toHaveTextContent(
      'Claude Code in a pane uses /work/.claude',
    )
    expect(mockStatusline).not.toHaveBeenCalled()
    await act(async () =>
      fireEvent.click(screen.getByRole('button', { name: 'Set it there too' })),
    )
    expect(mockStatusline).toHaveBeenCalledWith(true, ['p'])
    expect(mockFetch).toHaveBeenCalledTimes(2)
  })

  it('offers no pane dir while the status line is off, nor to a client that may not change it', async () => {
    const pane = { key: 'p', agent: 'claude' as const, name: '/work/.claude' }
    mockFetch.mockResolvedValue(status({}, { pendingDirs: [pane] }))
    render(<PlanLimitsSection />)
    await screen.findByRole('switch', { name: SWITCH })
    expect(screen.queryByTestId('plan-limits-pending')).toBeNull()
    cleanup()
    mockFetch.mockResolvedValue(
      status(
        { full: false, browserOnly: true },
        { installed: [{ key: 'c', agent: 'claude' }], pendingDirs: [pane] },
      ),
    )
    render(<PlanLimitsSection />)
    await screen.findByRole('switch', { name: SWITCH })
    expect(screen.queryByTestId('plan-limits-pending')).toBeNull()
  })

  it('cancels the status line, and names a dir the server did not', async () => {
    mockFetch.mockResolvedValue(status())
    render(<PlanLimitsSection />)
    await clickSwitch()
    await act(async () =>
      fireEvent.click(screen.getByRole('button', { name: 'Cancel' })),
    )
    expect(mockStatusline).not.toHaveBeenCalled()
    cleanup()
    mockFetch.mockResolvedValue(
      status({}, { installed: [{ key: 'c', agent: 'claude' }] }),
    )
    mockStatusline.mockResolvedValue([{ key: 'c', outcome: 'changed' }])
    render(<PlanLimitsSection />)
    await clickSwitch()
    expect(await screen.findByRole('status')).toHaveTextContent(
      'Not put back in :',
    )
  })

  it('names ~/.claude when the server names no dir, and nothing when the state cannot be read', async () => {
    mockFetch.mockResolvedValue(status({}, { default: undefined }))
    render(<PlanLimitsSection />)
    await clickSwitch()
    expect(screen.getByRole('dialog')).toHaveTextContent('~/.claude')
    cleanup()
    mockFetch.mockRejectedValue(new Error('down'))
    const { container } = render(<PlanLimitsSection />)
    await act(async () => {})
    expect(container).toBeEmptyDOMElement()
  })

  it('locks the status line with its reason, and shows a refusal by its code', async () => {
    mockFetch.mockResolvedValue(
      status({}, { available: false, reason: 'native_only' }),
    )
    render(<PlanLimitsSection />)
    expect(await screen.findByRole('switch', { name: SWITCH })).toBeDisabled()
    expect(screen.getByText(/not the container/)).toBeInTheDocument()
    cleanup()
    mockFetch.mockResolvedValue(status())
    mockStatusline.mockRejectedValue(
      new PlanLimitsError('plan_limits_statusline_managed'),
    )
    render(<PlanLimitsSection />)
    await clickSwitch()
    await act(async () =>
      fireEvent.click(
        screen.getByRole('button', { name: 'Change settings.json' }),
      ),
    )
    expect(await screen.findByRole('alert')).toHaveTextContent(
      "An administrator's policy",
    )
  })

  it('names the machine open, whose settings.json it changes', async () => {
    mockFetch.mockResolvedValue(status())
    render(<PlanLimitsSection machine={'pi\u202e'} />)
    expect(await screen.findByTestId('plan-limits-machine')).toHaveTextContent(
      'The plan limits of pi⟨U+202E⟩, the machine open now',
    )
    await clickSwitch()
    expect(
      screen.getByText(
        /changes the files on pi⟨U\+202E⟩, the machine open now/,
      ),
    ).toBeInTheDocument()
  })

  it('tells a server without sign-in that a signed-in browser turns it on', async () => {
    mockFetch.mockResolvedValue(status({ full: false, browserOnly: true }))
    render(<PlanLimitsSection />)
    expect(
      await screen.findByText(/this server runs without sign-in/),
    ).toBeInTheDocument()
    expect(statuslineSwitch()).toBeDisabled()
  })

  it('lets a server without sign-in turn it off', async () => {
    mockFetch.mockResolvedValue(
      status(
        { full: false, browserOnly: true },
        { installed: [{ key: 'claude-dir:x', agent: 'claude' }] },
      ),
    )
    mockStatusline.mockResolvedValue([])
    render(<PlanLimitsSection />)
    expect(
      await screen.findByText(/can only be turned off here/),
    ).toBeInTheDocument()
    expect(statuslineSwitch()).toBeEnabled()
    await clickSwitch()
    expect(mockStatusline).toHaveBeenCalledWith(false, [])
  })

  it('tells another machine reached from a server without sign-in that it only turns it off', async () => {
    mockFetch.mockResolvedValue(status({ full: false, browserOnly: true }))
    render(<PlanLimitsSection machine="pi" />)
    expect(
      await screen.findByText(/here it can only be turned off/),
    ).toBeInTheDocument()
  })

  it('tells a client that may not change it on another machine who may', async () => {
    mockFetch.mockResolvedValue(status({ full: false }))
    render(<PlanLimitsSection machine="pi" />)
    expect(
      await screen.findByText(
        /On another machine, only a browser signed in with the password/,
      ),
    ).toBeInTheDocument()
    expect(statuslineSwitch()).toBeDisabled()
  })

  it('shows a refusal of another Termote by its code', async () => {
    mockFetch.mockResolvedValue(status())
    mockStatusline.mockRejectedValue(
      new PlanLimitsError('plan_limits_browser_only'),
    )
    render(<PlanLimitsSection machine="pi" />)
    await clickSwitch()
    await act(async () =>
      fireEvent.click(
        screen.getByRole('button', { name: 'Change settings.json' }),
      ),
    )
    expect(await screen.findByRole('alert')).toHaveTextContent(
      'Plan limits are turned on only from a browser signed in',
    )
  })

  it('says nothing of a machine on this server', async () => {
    mockFetch.mockResolvedValue(status())
    render(<PlanLimitsSection machine="" />)
    await screen.findByRole('switch', { name: SWITCH })
    expect(screen.queryByTestId('plan-limits-machine')).toBeNull()
  })
})
