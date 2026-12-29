import { useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from 'react'
import {
  ArrowDownToLine,
  ArrowDownUp,
  ArrowUpFromLine,
  ChevronDown,
  ChevronUp,
  CircleAlert,
  CircleCheck,
  Clock,
  Info,
  ListChecks,
  MessageSquareReply,
  RotateCcw,
  ScrollText,
  SendHorizontal,
  SquareTerminal,
  Trash2,
  X,
} from 'lucide-react'
import { api } from '../api'
import type { LogKind, LogLine, TransferItem } from '../shared/types'
import { formatSize } from '../shared/util'
import { useLog } from '../logStore'
import { project, rubberband, springTo, VelocityTracker } from '../spring'
import type { TerminalStatus } from './TerminalView'
import { ContextMenu, IconButton, useVirtualRows } from './ui'

const logIcons: Record<LogKind, { icon: typeof Info; cls: string }> = {
  status: { icon: Info, cls: 'log-status' },
  command: { icon: SendHorizontal, cls: 'log-command' },
  response: { icon: MessageSquareReply, cls: 'log-response' },
  error: { icon: CircleAlert, cls: 'log-error' },
  listing: { icon: ListChecks, cls: 'log-status' },
}

const timeFormat = new Intl.DateTimeFormat(undefined, { hour: '2-digit', minute: '2-digit', second: '2-digit' })

export function LogView({ lines }: { lines: LogLine[] }) {
  const virtual = useVirtualRows(lines.length, 20)
  // Follow new lines while the user is at the bottom. Measured on scroll, not after an update: a large batch
  // would otherwise look like the user had scrolled away, and a full log (5000 lines) keeps the same length.
  const pinned = useRef(true)
  useLayoutEffect(() => {
    const el = virtual.ref.current
    if (el && pinned.current) el.scrollTop = el.scrollHeight
  }, [lines, virtual.ref])
  return (
    <div
      className="log"
      ref={virtual.setRef}
      role="log"
      aria-label="Activity"
      tabIndex={0}
      onScroll={(e) => {
        const el = e.currentTarget
        pinned.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24
      }}
    >
      {lines.length === 0 && <div className="empty small">No messages yet. Connection activity appears here.</div>}
      <div style={{ height: virtual.padTop }} />
      {lines.slice(virtual.start, virtual.end).map((l) => {
        const { icon: Icon, cls } = logIcons[l.kind]
        return (
          <div key={l.id} className={`log-line ${cls}`}>
            <span className="log-time">{timeFormat.format(l.time)}</span>
            <Icon size={13} aria-label={l.kind === 'error' ? 'Error' : undefined} />
            <span className="log-text" title={l.text}>{l.text}</span>
          </div>
        )
      })}
      <div style={{ height: virtual.padBottom }} />
    </div>
  )
}

type Filter = 'queued' | 'failed' | 'finished'
const isMac = api.platform === 'darwin'

export type DockPanel = 'activity' | 'transfers' | 'terminal'

const emptyText: Record<Filter, string> = {
  queued: 'Drag files between the panes to transfer them.',
  failed: 'No failed transfers.',
  finished: 'Finished transfers appear here.',
}

const filters: { id: Filter; label: string; icon: typeof Clock }[] = [
  { id: 'queued', label: 'Queued', icon: Clock },
  { id: 'failed', label: 'Failed', icon: CircleAlert },
  { id: 'finished', label: 'Done', icon: CircleCheck },
]

const terminalStatusText: Record<TerminalStatus, string> = { connecting: 'connecting…', connected: '', disconnected: 'ended' }
const terminalStatusLabel: Record<TerminalStatus, string> = { connecting: 'Connecting', connected: 'Connected', disconnected: 'Ended' }

/** What the dock needs to show the terminal tab. */
export interface DockTerminal {
  /** Null until a terminal has been opened. */
  status: TerminalStatus | null
  label: string
  /** Buttons shown on the right of the tab bar while the terminal tab is open. */
  actions: ReactNode
  view: ReactNode
}

/** The bottom dock: Activity (message log), Transfers and Terminal tabs, resizable and collapsible. */
export function Dock(props: {
  panel: DockPanel
  open: boolean
  maximized: boolean
  height: number
  onPanel: (panel: DockPanel) => void
  onOpen: (open: boolean) => void
  onResize: (height: number) => void
  items: TransferItem[]
  siteName: (id: string) => string
  onRemove: (ids: string[]) => void
  onRetry: (ids: string[]) => void
  terminal: DockTerminal
}) {
  const [filter, setFilter] = useState<Filter>('queued')
  const groups = useMemo(() => {
    const g: Record<Filter, TransferItem[]> = { queued: [], failed: [], finished: [] }
    // Running items first, then waiting ones in queue order: one pass, no sort (queues can be huge).
    const waiting: TransferItem[] = []
    for (const i of props.items) {
      if (i.status === 'transferring') g.queued.push(i)
      else if (i.status === 'queued') waiting.push(i)
      else g[i.status].push(i)
    }
    for (const i of waiting) g.queued.push(i)
    g.finished.sort((a, b) => (b.finishedAt ?? 0) - (a.finishedAt ?? 0))
    return g
  }, [props.items])
  const log = useLog()
  const errors = useMemo(() => {
    let n = 0
    for (const l of log) if (l.kind === 'error') n++
    return n
  }, [log])
  const { panel, open, terminal } = props
  const show = (p: DockPanel) => {
    // A tab picked while the dock is closing keeps it open.
    if (open) {
      stopSpring()
      setLive(null)
    }
    props.onPanel(p)
    props.onOpen(true)
  }

  // The dock's height springs between states. `live` overrides the stored height while a drag or a spring
  // runs; every gesture starts from the height on screen, so a moving dock can be grabbed again at any time.
  const [live, setLive] = useState<number | null>(null)
  const [resizing, setResizing] = useState(false)
  const spring = useRef<(() => void) | null>(null)
  const shown = live ?? props.height
  const shownRef = useRef(shown)
  shownRef.current = shown
  const BAR = 41 // the tab bar and the top border: the dock's collapsed height
  const MIN = 140
  const maxHeight = () => Math.max(MIN, window.innerHeight - 240)
  const clampHeight = (h: number) => Math.max(MIN, Math.min(maxHeight(), h))
  const stopSpring = () => {
    spring.current?.()
    spring.current = null
  }
  useEffect(() => stopSpring, [])
  const animate = (to: number, velocity: number, done: () => void) => {
    stopSpring()
    spring.current = springTo(shownRef.current, to, { velocity }, setLive, () => {
      spring.current = null
      done()
      setLive(null)
    })
  }
  const close = (velocity = 0) => animate(BAR, velocity, () => props.onOpen(false))
  // Opening grows the dock up from its tab bar, toward where the user is looking.
  const wasOpen = useRef(open)
  useLayoutEffect(() => {
    if (open && !wasOpen.current && !props.maximized) {
      shownRef.current = BAR
      setLive(BAR)
      animate(props.height, 0, () => {})
    }
    wasOpen.current = open
  }, [open])

  // Drag the top edge (or focus it and use the arrow keys) to resize. The edge follows the pointer 1:1, gives
  // way past the limits, and on release keeps the pointer's speed: a firm flick down closes the dock.
  const startResize = (e: React.PointerEvent) => {
    if (e.button !== 0) return
    stopSpring()
    const handle = e.currentTarget as HTMLElement
    handle.setPointerCapture(e.pointerId)
    const startY = e.clientY
    const startHeight = shownRef.current
    const tracker = new VelocityTracker()
    tracker.add(startHeight)
    setResizing(true)
    const move = (ev: PointerEvent) => {
      const raw = startHeight + startY - ev.clientY
      const max = maxHeight()
      const h = raw > max ? max + rubberband(raw - max, window.innerHeight) : raw < MIN ? MIN - rubberband(MIN - raw, window.innerHeight) : raw
      tracker.add(raw)
      setLive(h)
    }
    const up = () => {
      handle.removeEventListener('pointermove', move)
      handle.removeEventListener('pointerup', up)
      handle.removeEventListener('pointercancel', up)
      setResizing(false)
      const velocity = tracker.velocity()
      // Decide from where the gesture was heading, not where it was let go.
      const resting = shownRef.current + project(velocity)
      if (resting < MIN - 60) return close(velocity)
      const target = clampHeight(shownRef.current)
      animate(target, velocity, () => props.onResize(target))
    }
    handle.addEventListener('pointermove', move)
    handle.addEventListener('pointerup', up)
    handle.addEventListener('pointercancel', up)
  }
  const resizeKey = (e: KeyboardEvent) => {
    const step = e.key === 'ArrowUp' ? 16 : e.key === 'ArrowDown' ? -16 : 0
    if (!step) return
    e.preventDefault()
    stopSpring()
    setLive(null)
    props.onResize(clampHeight(shownRef.current + step))
  }
  // Left/Right move between the tabs, as in any tab strip.
  const tabKey = (e: KeyboardEvent) => {
    if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return
    const tabs = [...e.currentTarget.querySelectorAll<HTMLElement>('[role="tab"]')]
    const i = tabs.indexOf(document.activeElement as HTMLElement)
    if (i < 0) return
    e.preventDefault()
    tabs[(i + (e.key === 'ArrowRight' ? 1 : -1) + tabs.length) % tabs.length].focus()
  }

  const tab = (id: DockPanel, icon: typeof Clock, label: string, extra?: ReactNode) => {
    const Icon = icon
    const active = open && panel === id
    return (
      <button
        type="button"
        role="tab"
        aria-selected={active}
        className={active ? 'active' : ''}
        title={active ? `Hide ${label.toLowerCase()}` : undefined}
        onClick={() => (active ? close() : show(id))}
      >
        <Icon size={15} />
        {label}
        {extra}
      </button>
    )
  }

  return (
    <section
      className={`dock${open ? '' : ' collapsed'}${open && props.maximized ? ' maximized' : ''}${resizing ? ' resizing' : ''}`}
      style={open && !props.maximized ? { height: shown } : undefined}
    >
      {open && !props.maximized && (
        <div
          className="dock-resize"
          role="separator"
          aria-orientation="horizontal"
          aria-label="Resize panel"
          aria-valuenow={Math.round(shown)}
          tabIndex={0}
          onPointerDown={startResize}
          onKeyDown={resizeKey}
        />
      )}
      <div className="dock-bar">
        <div className="dock-tabs" role="tablist" aria-label="Panels" onKeyDown={tabKey}>
          {tab('activity', ScrollText, 'Activity', errors > 0 && <span className="badge error" aria-label={`${errors} ${errors === 1 ? 'error' : 'errors'}`}>{errors}</span>)}
          {tab('transfers', ArrowDownUp, 'Transfers', groups.queued.length > 0 && <span className="badge" aria-label={`${groups.queued.length} queued`}>{groups.queued.length}</span>)}
          {tab('terminal', SquareTerminal, 'Terminal', terminal.status && (
            <>
              <span className={`status-dot ${terminal.status}`} role="img" aria-label={terminalStatusLabel[terminal.status]} title={terminalStatusLabel[terminal.status]} />
              {terminalStatusText[terminal.status] && <span className="muted">{terminalStatusText[terminal.status]}</span>}
            </>
          ))}
        </div>
        <span className="spacer" />
        {open && panel === 'transfers' && (
          <div className="segmented" role="group" aria-label="Show transfers">
            {filters.map((f) => (
              <button key={f.id} type="button" className={filter === f.id ? 'active' : ''} aria-pressed={filter === f.id} onClick={() => setFilter(f.id)}>
                {f.label}
                <span className="count">{groups[f.id].length}</span>
              </button>
            ))}
          </div>
        )}
        {open && panel === 'terminal' && (
          <>
            {terminal.label && <span className="term-label">{terminal.label}</span>}
            {terminal.actions}
          </>
        )}
        <IconButton icon={open ? ChevronDown : ChevronUp} label={open ? 'Hide panel' : 'Show panel'} onClick={() => (open ? close() : props.onOpen(true))} />
      </div>
      {open && panel === 'activity' && <LogView lines={log} />}
      {open && panel === 'transfers' && (
        <TransferList items={groups[filter]} filter={filter} siteName={props.siteName} onRemove={props.onRemove} onRetry={props.onRetry} />
      )}
      {terminal.view}
    </section>
  )
}

function TransferList(props: {
  items: TransferItem[]
  filter: Filter
  siteName: (id: string) => string
  onRemove: (ids: string[]) => void
  onRetry: (ids: string[]) => void
}) {
  const { items: rows, filter } = props
  const [selected, setSelected] = useState<Set<string>>(new Set())
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null)
  const virtual = useVirtualRows(rows.length, 40)
  const ids = rows.filter((r) => selected.has(r.id)).map((r) => r.id)
  return (
    <div
      className="queue-rows"
      ref={virtual.setRef}
      role="listbox"
      aria-multiselectable
      aria-label="Transfers"
      tabIndex={0}
      onKeyDown={(e) => {
        if (!ids.length) return
        if (e.key === 'Delete' || (e.key === 'Backspace' && e.metaKey)) props.onRemove(ids)
      }}
      onContextMenu={(e) => {
        e.preventDefault()
        setMenu({ x: e.clientX, y: e.clientY })
      }}
    >
      {rows.length === 0 && <div className="empty">{emptyText[filter]}</div>}
      <div style={{ height: virtual.padTop }} />
      {rows.slice(virtual.start, virtual.end).map((item) => {
        const pct = item.size ? Math.min(100, (item.transferred / item.size) * 100) : 0
        const Dir = item.direction === 'download' ? ArrowDownToLine : ArrowUpFromLine
        return (
          <div
            key={item.id}
            role="option"
            aria-selected={selected.has(item.id)}
            className={`queue-row${selected.has(item.id) ? ' selected' : ''}`}
            onMouseDown={(e) => {
              // On macOS, Control-click is a right click.
              const contextClick = e.button === 2 || (isMac && e.ctrlKey)
              if (contextClick && selected.has(item.id)) return
              const next = new Set(!contextClick && (e.ctrlKey || e.metaKey) ? selected : [])
              if (next.has(item.id)) next.delete(item.id)
              else next.add(item.id)
              setSelected(next)
            }}
          >
            <Dir size={15} className={item.direction} aria-label={item.direction === 'download' ? 'Download' : 'Upload'} />
            <div className="queue-paths">
              <span className="queue-local" title={item.localPath}>{item.localPath}</span>
              <span className="queue-remote" title={`${props.siteName(item.siteID)} ${item.remotePath}`}>
                {props.siteName(item.siteID)} · {item.remotePath}
              </span>
            </div>
            <div className="queue-status">
              {item.status === 'transferring' ? (
                <>
                  <div className="progress"><div style={{ width: `${pct}%` }} /></div>
                  <span>
                    {formatSize(item.transferred)}
                    {item.size ? ` / ${formatSize(item.size)}` : ''}
                    {item.speed ? ` · ${formatSize(item.speed)}/s` : ''}
                  </span>
                </>
              ) : item.status === 'failed' ? (
                <span className="error-text" title={item.error}>{item.error}</span>
              ) : item.status === 'finished' ? (
                <span>{item.error ?? formatSize(item.size)}</span>
              ) : (
                <span>{formatSize(item.size)}</span>
              )}
            </div>
          </div>
        )
      })}
      <div style={{ height: virtual.padBottom }} />
      {menu && (
        <ContextMenu
          x={menu.x}
          y={menu.y}
          onClose={() => setMenu(null)}
          items={[
            { label: 'Retry', icon: RotateCcw, onClick: () => props.onRetry(ids), disabled: filter !== 'failed' || !ids.length },
            { label: filter === 'queued' ? 'Cancel' : 'Remove', icon: filter === 'queued' ? X : Trash2, onClick: () => props.onRemove(ids), disabled: !ids.length },
            'separator',
            { label: 'Select All', onClick: () => setSelected(new Set(rows.map((r) => r.id))) },
            { label: `Remove All ${filters.find((f) => f.id === filter)!.label}`, icon: Trash2, danger: true, onClick: () => props.onRemove(rows.map((r) => r.id)), disabled: !rows.length },
          ]}
        />
      )}
    </div>
  )
}
