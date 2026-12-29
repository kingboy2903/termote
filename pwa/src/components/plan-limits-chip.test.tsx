import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { OverviewAccount } from '../hooks/use-mux-api'

const { overview, overviewReads } = vi.hoisted(() => ({
  overview: { accounts: [] as OverviewAccount[] },
  overviewReads: vi.fn(),
}))
vi.mock('../hooks/use-agent-overview', () => ({
  useOverviewAccounts: (...a: unknown[]) => ({
    ...overviewReads(...a),
    panes: new Map(),
    accounts: overview.accounts,
    loaded: true,
    error: false,
  }),
}))

import { writeSettingsPatch } from '../hooks/use-settings'
import { HeaderPopover, PlanLimitsChip } from './plan-limits-chip'

const NOW = Date.now()
const at = (ms: number) => new Date(NOW + ms).toISOString()
const CLAUDE: OverviewAccount = {
  key: 'c',
  agent: 'claude',
  source: 'statusline',
  updatedAt: at(-60_000),
  windows: [
    {
      usedPercent: 17,
      windowMinutes: 300,
      kind: 'session',
      resetsAt: at(3_600_000),
    },
    { usedPercent: 92, windowMinutes: 10080, kind: 'weekly' },
    { usedPercent: 63, windowMinutes: 10080, kind: 'weekly', model: 'Fable' },
  ],
}
const CODEX: OverviewAccount = {
  key: 'x',
  agent: 'codex',
  plan: 'plus',
  source: 'transcript',
  updatedAt: at(-60_000),
  windows: [{ usedPercent: 10, windowMinutes: 10080 }],
}

beforeEach(() => {
  overview.accounts = [CLAUDE, CODEX]
})
afterEach(() => {
  cleanup()
  vi.clearAllMocks()
  writeSettingsPatch({ planLimitsMode: 'used', planLimitsWindow: 'weekly' })
})

const chip = () => screen.getByTestId('plan-limits-chip')
const popover = () => screen.queryByRole('dialog', { name: 'Plan limits' })

describe('PlanLimitsChip', () => {
  it("shows each agent's weekly window used, coloured by the fullest", () => {
    render(<PlanLimitsChip variant="full" pollInterval={5000} />)
    expect(chip()).toHaveAccessibleName(
      'Plan limits: Claude Code Weekly 92% used, Codex Weekly 10% used',
    )
    expect(chip()).toHaveAttribute('data-level', 'danger')
    expect(chip()).toHaveTextContent('92%')
  })

  it('shows the share left, or the session window, as Settings says', () => {
    writeSettingsPatch({
      planLimitsMode: 'remaining',
      planLimitsWindow: 'session',
    })
    render(<PlanLimitsChip variant="full" pollInterval={5000} />)
    expect(chip()).toHaveAccessibleName(
      'Plan limits: Claude Code Session 83% left',
    )
    expect(chip()).toHaveTextContent('83% left')
  })

  it('hides when plan limits are off or there is no account', () => {
    writeSettingsPatch({ planLimitsMode: 'off' })
    overviewReads.mockClear()
    const { unmount } = render(
      <PlanLimitsChip variant="full" pollInterval={5000} />,
    )
    expect(screen.queryByTestId('plan-limits-chip')).toBeNull()
    // Off, the overview is not polled at all
    expect(overviewReads).not.toHaveBeenCalled()
    unmount()
    writeSettingsPatch({ planLimitsMode: 'used' })
    overview.accounts = []
    render(<PlanLimitsChip variant="rail" pollInterval={5000} />)
    expect(screen.queryByTestId('plan-limits-chip')).toBeNull()
    // Shown, it reads the accounts
    expect(overviewReads).toHaveBeenCalledWith(5000)
  })

  it.each(['full', 'rail', 'header'] as const)(
    'opens the popover from the %s chip',
    async (variant) => {
      render(<PlanLimitsChip variant={variant} pollInterval={5000} />)
      await act(async () => fireEvent.click(chip()))
      const pop = screen.getByRole('dialog', { name: 'Plan limits' })
      expect(pop).toHaveTextContent('Weekly · Fable')
      expect(pop).toHaveTextContent('from the status line')
      expect(pop).toHaveTextContent('from the transcript')
      expect(pop).toHaveTextContent('resets in')
      // Nothing to refresh or confirm: no provider is asked
      expect(within(pop).queryByRole('button')).toBeNull()
    },
  )

  it.each([
    // A phone: the header chip left of the middle, the panel 374 wide
    ['header', 390, { left: 110, right: 163, top: 40, bottom: 72 }, 374, '8px'],
    // A desktop header: hung from the chip's right edge
    [
      'header',
      1280,
      { left: 900, right: 1000, top: 8, bottom: 40 },
      384,
      '616px',
    ],
    // The sidebar's footer near the right edge of a narrow window
    ['full', 400, { left: 200, right: 260, top: 500, bottom: 540 }, 384, '8px'],
  ] as const)(
    'keeps the %s popover inside a %ipx window',
    async (variant, vw, rect, width, left) => {
      const innerWidth = window.innerWidth
      Object.defineProperty(window, 'innerWidth', {
        configurable: true,
        value: vw,
      })
      const offsetWidth = vi
        .spyOn(HTMLElement.prototype, 'offsetWidth', 'get')
        .mockReturnValue(width)
      try {
        render(<PlanLimitsChip variant={variant} pollInterval={5000} />)
        vi.spyOn(chip(), 'getBoundingClientRect').mockReturnValue({
          ...rect,
          x: rect.left,
          y: rect.top,
          width: rect.right - rect.left,
          height: rect.bottom - rect.top,
          toJSON: () => ({}),
        })
        await act(async () => fireEvent.click(chip()))
        const pop = screen.getByRole('dialog', { name: 'Plan limits' })
        expect(pop.style.left).toBe(left)
        expect(pop.style.right).toBe('')
      } finally {
        offsetWidth.mockRestore()
        Object.defineProperty(window, 'innerWidth', {
          configurable: true,
          value: innerWidth,
        })
      }
    },
  )

  it('closes on Escape with the focus back on the chip', async () => {
    render(<PlanLimitsChip variant="full" pollInterval={5000} />)
    await act(async () => fireEvent.click(chip()))
    const pop = screen.getByRole('dialog', { name: 'Plan limits' })
    fireEvent.keyDown(pop, { key: 'Tab' })
    fireEvent.keyDown(pop, { key: 'Escape' })
    expect(screen.queryByRole('dialog', { name: 'Plan limits' })).toBeNull()
    expect(chip()).toHaveFocus()
  })

  it('dims a stale account and leaves out an agent without one', async () => {
    overview.accounts = [{ ...CLAUDE, updatedAt: at(-3_600_000) }]
    for (const variant of ['full', 'header'] as const) {
      const { unmount } = render(
        <PlanLimitsChip variant={variant} pollInterval={5000} />,
      )
      expect(chip()).toHaveAccessibleName(
        'Plan limits: Claude Code Weekly 92% used',
      )
      // A stale number colours nothing
      expect(chip()).toHaveAttribute('data-level', 'normal')
      expect(chip().querySelector('.opacity-60')).not.toBeNull()
      unmount()
    }
  })

  it('says when no window is running', () => {
    overview.accounts = [{ ...CODEX, windows: [] }]
    render(<PlanLimitsChip variant="full" pollInterval={5000} />)
    expect(chip()).toHaveAccessibleName('Plan limits: no numbers yet')
    expect(chip()).toHaveTextContent('—')
  })

  it('closes on a tap outside, not inside', async () => {
    render(<PlanLimitsChip variant="full" pollInterval={5000} />)
    await act(async () => fireEvent.click(chip()))
    const pop = screen.getByRole('dialog', { name: 'Plan limits' })
    fireEvent.pointerDown(pop)
    expect(popover()).not.toBeNull()
    fireEvent.pointerDown(document.body)
    expect(popover()).toBeNull()
    // The chip toggles it too
    await act(async () => fireEvent.click(chip()))
    await act(async () => fireEvent.click(chip()))
    expect(popover()).toBeNull()
  })

  it('wraps Tab and Shift+Tab around the popover', () => {
    const rect = new DOMRect(10, 10, 20, 20)
    render(
      <HeaderPopover
        anchor={rect}
        placement="below"
        label="Popover"
        testId="popover"
        onClose={() => {}}
      >
        <button type="button">First</button>
        <button type="button">Last</button>
      </HeaderPopover>,
    )
    const pop = screen.getByRole('dialog', { name: 'Popover' })
    const first = within(pop).getByRole('button', { name: 'First' })
    const last = within(pop).getByRole('button', { name: 'Last' })
    last.focus()
    fireEvent.keyDown(pop, { key: 'Tab' })
    expect(first).toHaveFocus()
    fireEvent.keyDown(pop, { key: 'Tab', shiftKey: true })
    expect(last).toHaveFocus()
    // A key it does not handle changes nothing
    fireEvent.keyDown(pop, { key: 'a' })
    expect(last).toHaveFocus()
    // Inside, Tab and Shift+Tab are the browser's
    fireEvent.keyDown(pop, { key: 'Tab', shiftKey: true })
    expect(last).toHaveFocus()
    first.focus()
    fireEvent.keyDown(pop, { key: 'Tab' })
    expect(first).toHaveFocus()
    // From the panel itself, Shift+Tab goes to the last
    pop.focus()
    fireEvent.keyDown(pop, { key: 'Tab', shiftKey: true })
    expect(last).toHaveFocus()
  })
})
