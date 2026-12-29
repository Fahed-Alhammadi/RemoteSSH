import { useEffect, useRef, useState } from 'react'
import { FitAddon } from '@xterm/addon-fit'
import { Terminal, type ITheme } from '@xterm/xterm'
import '@xterm/xterm/css/xterm.css'
import { ClipboardPaste, Copy, Eraser, TextSelect } from 'lucide-react'
import type { TerminalEvent } from '../shared/api'
import { errorMessage, hasControlChars, RemotePath, shellQuote } from '../shared/util'
import { api } from '../api'
import { useDropTarget, type OwnDragPayload } from '../drag'
import { ShellSize } from '../shellSize'
import { ContextMenu } from './ui'

export type TerminalStatus = 'connecting' | 'connected' | 'disconnected'

/** A shell to show: a new `key` starts it; with `reuse`, a running shell just changes to `dir` instead. */
export interface TerminalRequest {
  key: number
  dir: string | null
  reuse: boolean
}

const isMac = api.platform === 'darwin'

/** Terminal colours come from the --term-* tokens in styles.css (ink in both themes). */
function readTheme(): ITheme {
  const css = getComputedStyle(document.documentElement)
  const v = (name: string) => css.getPropertyValue(`--term-${name}`).trim()
  const ansi = {
    black: v('black'),
    red: v('red'),
    green: v('green'),
    yellow: v('yellow'),
    blue: v('blue'),
    magenta: v('magenta'),
    cyan: v('cyan'),
    white: v('white'),
  }
  return {
    background: v('bg'),
    foreground: v('fg'),
    cursor: v('cursor'),
    cursorAccent: v('bg'),
    selectionBackground: v('selection'),
    ...ansi,
    brightBlack: v('bright-black'),
    brightRed: ansi.red,
    brightGreen: ansi.green,
    brightYellow: ansi.yellow,
    brightBlue: ansi.blue,
    brightMagenta: ansi.magenta,
    brightCyan: ansi.cyan,
    brightWhite: v('bright-white'),
  }
}

export function TerminalView(props: {
  request: TerminalRequest
  visible: boolean
  onStatus: (status: TerminalStatus) => void
}) {
  const host = useRef<HTMLDivElement>(null)
  const panel = useRef<HTMLDivElement>(null)
  const term = useRef<{ xterm: Terminal; fit: FitAddon; show: (e: TerminalEvent) => void } | null>(null)
  const shellID = useRef<number | null>(null)
  const size = useRef(new ShellSize((id, cols, rows) => void api.terminalResize(id, cols, rows)))
  /** Output for shells whose id the renderer has not received yet. */
  const early = useRef(new Map<number, TerminalEvent[]>())
  const onStatus = useRef(props.onStatus)
  onStatus.current = props.onStatus
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null)

  const copy = () => {
    const text = term.current?.xterm.getSelection()
    if (text) navigator.clipboard.writeText(text).catch(() => undefined)
  }
  const paste = () => void navigator.clipboard.readText().then((text) => text && term.current?.xterm.paste(text), () => undefined)

  // Create the terminal once.
  useEffect(() => {
    const xterm = new Terminal({
      fontFamily: getComputedStyle(document.documentElement).getPropertyValue('--mono'),
      fontSize: 13,
      cursorBlink: true,
      scrollback: 5000,
      theme: readTheme(),
    })
    const fit = new FitAddon()
    xterm.loadAddon(fit)
    xterm.open(host.current!)

    // Ctrl+C stays "interrupt"; on Windows/Linux copy and paste are Ctrl+Shift+C/V like other terminals.
    xterm.attachCustomKeyEventHandler((e) => {
      if (e.type !== 'keydown') return true
      if (e.ctrlKey && !e.shiftKey && e.code === 'Backquote') return false // App handles Ctrl+` (show/hide the terminal).
      if (!isMac && e.ctrlKey && e.shiftKey && (e.code === 'KeyC' || e.code === 'KeyV')) {
        e.preventDefault()
        if (e.code === 'KeyC') copy()
        else paste()
        return false
      }
      return true
    })
    const subs = [
      xterm.onData((data) => shellID.current != null && void api.terminalInput(shellID.current, data)),
      xterm.onResize(({ cols, rows }) => size.current.changed(cols, rows)),
    ]
    const show = (e: TerminalEvent) => {
      // The ack after drawing lets the main process pause the SSH channel while xterm is behind.
      if (e.data) xterm.write(e.data, () => void api.terminalAck(e.id, e.data.length))
      if (e.ended) {
        xterm.write(`\r\n\x1b[2m[Session ended: ${e.ended}]\x1b[0m\r\n`)
        shellID.current = null
        size.current.closed()
        onStatus.current('disconnected')
      }
    }
    term.current = { xterm, fit, show }
    const offTerminal = api.onTerminal((events) => {
      for (const e of events) {
        if (e.id === shellID.current) show(e)
        else early.current.set(e.id, [...(early.current.get(e.id) ?? []), e])
      }
    })

    const resize = new ResizeObserver(() => host.current?.offsetWidth && fit.fit())
    resize.observe(host.current!)

    return () => {
      resize.disconnect()
      offTerminal()
      subs.forEach((s) => s.dispose())
      if (shellID.current != null) void api.terminalClose(shellID.current)
      shellID.current = null
      size.current.closed()
      xterm.dispose()
      term.current = null
    }
  }, [])

  // Start a shell for each new request (or cd in the running one).
  const { key, dir, reuse } = props.request
  useEffect(() => {
    const t = term.current
    if (!t) return
    const { xterm, fit, show } = t
    if (reuse && shellID.current != null && dir) {
      if (hasControlChars(dir)) xterm.write('\r\n\x1b[31mThis folder name contains control characters; not changing directory.\x1b[0m\r\n')
      else void api.terminalInput(shellID.current, ` cd -- ${shellQuote(dir)}\r`)
      xterm.focus()
      return
    }
    if (shellID.current != null) void api.terminalClose(shellID.current)
    shellID.current = null
    size.current.closed()
    let cancelled = false
    xterm.reset()
    fit.fit()
    onStatus.current('connecting')
    const { cols, rows } = xterm
    size.current.changed(cols, rows)
    api.terminalOpen(cols, rows, dir).then(
      (id) => {
        if (cancelled) return void api.terminalClose(id)
        shellID.current = id
        size.current.opened(id, cols, rows)
        onStatus.current('connected')
        for (const e of early.current.get(id) ?? []) show(e)
        early.current.clear()
        xterm.focus()
      },
      (e) => {
        early.current.clear()
        if (cancelled) return
        // Parts of the message may come from the server: no escape sequences.
        xterm.write(`\x1b[31m${errorMessage(e).replace(/[\x00-\x1f\x7f-\x9f]+/g, ' ')}\x1b[0m\r\n`)
        onStatus.current('disconnected')
      },
    )
    return () => {
      cancelled = true
    }
  }, [key])

  useEffect(() => {
    if (!props.visible || !term.current) return
    term.current.fit.fit()
    term.current.xterm.focus()
  }, [props.visible])

  // Remote files dropped from the remote pane are typed as quoted paths.
  const onDrop = (payload: OwnDragPayload) => {
    // Control characters would act on the line editor before the quotes count (see hasControlChars).
    const paths = payload.entries.map((f) => RemotePath.join(payload.dir, f.name)).filter((p) => !hasControlChars(p))
    if (!paths.length) return
    term.current?.xterm.paste(paths.map(shellQuote).join(' ') + ' ')
    term.current?.xterm.focus()
  }
  useDropTarget(panel, (p) => p.side === 'remote' && props.visible, onDrop)

  return (
    <div
      ref={panel}
      className="term-panel"
      hidden={!props.visible}
      onContextMenu={(e) => {
        e.preventDefault()
        setMenu({ x: e.clientX, y: e.clientY })
      }}
    >
      <div className="term-host" ref={host} />
      {menu && (
        <ContextMenu
          x={menu.x}
          y={menu.y}
          onClose={() => setMenu(null)}
          items={[
            { label: 'Copy', icon: Copy, disabled: !term.current?.xterm.hasSelection(), onClick: copy },
            { label: 'Paste', icon: ClipboardPaste, onClick: paste },
            'separator',
            { label: 'Select All', icon: TextSelect, onClick: () => term.current?.xterm.selectAll() },
            { label: 'Clear', icon: Eraser, onClick: () => term.current?.xterm.clear() },
          ]}
        />
      )}
    </div>
  )
}
