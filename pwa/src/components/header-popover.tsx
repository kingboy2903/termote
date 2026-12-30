import {
  type CSSProperties,
  type KeyboardEvent,
  type ReactNode,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from 'react'

const FOCUSABLE =
  'button:not([disabled]), a[href], [tabindex]:not([tabindex="-1"])'

interface HeaderPopoverProps {
  anchor: DOMRect
  placement: 'above' | 'below'
  label: string
  testId: string
  onClose: () => void
  children: ReactNode
}

// A popover fixed beside its button (a sidebar clips what overflows it),
// kept inside the window, focus kept inside it until Escape or a tap
// outside closes it.
export function HeaderPopover({
  anchor,
  placement,
  label,
  testId,
  onClose,
  children,
}: HeaderPopoverProps) {
  const id = useId()
  const panelRef = useRef<HTMLDivElement>(null)
  // The panel's rendered width, measured before it paints
  const [width, setWidth] = useState<number | null>(null)
  useLayoutEffect(() => {
    setWidth(panelRef.current?.offsetWidth || null)
  }, [])
  useEffect(() => {
    panelRef.current?.focus({ preventScroll: true })
  }, [])
  useEffect(() => {
    const onDown = (e: PointerEvent) => {
      if (panelRef.current?.contains(e.target as Node)) return
      onClose()
    }
    document.addEventListener('pointerdown', onDown)
    return () => document.removeEventListener('pointerdown', onDown)
  }, [onClose])

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key === 'Escape') {
      e.preventDefault()
      e.stopPropagation()
      onClose()
      return
    }
    if (e.key !== 'Tab') return
    const items = [...e.currentTarget.querySelectorAll<HTMLElement>(FOCUSABLE)]
    if (items.length === 0) return
    const first = items[0]
    const last = items[items.length - 1]
    const active = document.activeElement
    if (e.shiftKey && (active === first || active === e.currentTarget)) {
      e.preventDefault()
      last.focus()
    } else if (!e.shiftKey && active === last) {
      e.preventDefault()
      first.focus()
    }
  }

  // Kept inside the window: on a phone the header chip sits left of the
  // middle, and a panel hung from its right edge would run off the left one
  const vw = window.innerWidth
  const w = width ?? Math.min(384, vw - 16)
  const left = Math.max(
    8,
    Math.min(
      placement === 'above' ? anchor.left : anchor.right - w,
      vw - 8 - w,
    ),
  )
  const style: CSSProperties =
    placement === 'above'
      ? { left, bottom: Math.max(8, window.innerHeight - anchor.top + 6) }
      : { left, top: anchor.bottom + 6 }
  return (
    <div
      ref={panelRef}
      id={id}
      role="dialog"
      aria-modal="false"
      aria-label={label}
      tabIndex={-1}
      onKeyDown={onKeyDown}
      data-testid={testId}
      style={style}
      className="fixed z-50 flex max-h-[min(70vh,32rem)] w-[min(24rem,calc(100vw-16px))] flex-col gap-2.5 overflow-y-auto rounded-panel border border-border bg-surface p-3.5 text-[12px] shadow-xl outline-none ui-terminal:bg-bg"
    >
      {children}
    </div>
  )
}
