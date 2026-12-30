import { fireEvent, render, screen, within } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import { HeaderPopover } from './header-popover'

describe('HeaderPopover', () => {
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
