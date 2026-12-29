import { useState } from 'react'
import { effectivePort, effectiveUser } from './shared/site'
import type { Site } from './shared/types'
import type { DockPanel } from './components/LogQueue'
import type { TerminalRequest, TerminalStatus } from './components/TerminalView'

/** `server`: the login the shell belongs to. The label alone may fit several sites. */
type TerminalSession = TerminalRequest & { label: string; server: string }

/**
 * The bottom dock (Activity / Transfers / Terminal) and its terminal. `site` is the connected site when it allows a
 * shell (SFTP), else null; `remotePath` is the folder in view, where a new shell starts.
 */
export function useDock(site: Site | null, remotePath: string | null, onError: (message: string) => void) {
  const [panel, setPanel] = useState<DockPanel>('activity')
  const [open, setOpen] = useState(true)
  const [height, setHeight] = useState(220)
  const [terminal, setTerminal] = useState<TerminalSession | null>(null)
  const [terminalStatus, setTerminalStatus] = useState<TerminalStatus>('disconnected')
  const [terminalMax, setTerminalMax] = useState(false)

  const canTerminal = site != null
  const terminalActive = open && panel === 'terminal'

  const setTerminalActive = (show: boolean) => {
    if (show) {
      setPanel('terminal')
      setOpen(true)
    } else if (panel === 'terminal') setPanel('transfers')
  }

  /** Shows the terminal; with `reuse`, a running shell changes to `dir` instead of a new one starting. */
  const openTerminal = (dir: string | null, reuse: boolean) => {
    if (!site) return onError('The terminal needs a connection to an SFTP site.')
    const port = effectivePort(site)
    const label = `${effectiveUser(site)}@${site.host}${port === 22 ? '' : `:${port}`}`
    const server = `${site.id} ${label}`
    // A running shell on another server is replaced rather than sent a cd.
    const same = reuse && terminal?.server === server && terminalStatus === 'connected'
    setTerminal((t) => ({ key: (t?.key ?? 0) + 1, dir, reuse: same, label, server }))
    setTerminalActive(true)
  }

  /** Shows the terminal tab, starting a shell when none is open and the site allows one. */
  const showTerminal = (show: boolean) => {
    if (show && !terminal && canTerminal) openTerminal(remotePath, false)
    else setTerminalActive(show)
  }

  const closeTerminal = () => {
    setTerminal(null)
    setTerminalActive(false)
    setTerminalMax(false)
    setTerminalStatus('disconnected')
  }

  const toggleLog = () => {
    if (open && panel === 'activity') setOpen(false)
    else {
      setPanel('activity')
      setOpen(true)
    }
  }

  return {
    panel,
    open,
    height,
    setOpen,
    setHeight,
    /** Picks a tab; the Terminal tab may start a shell. */
    selectPanel: (p: DockPanel) => (p === 'terminal' ? showTerminal(true) : setPanel(p)),
    toggleLog,
    terminal,
    terminalStatus,
    setTerminalStatus,
    terminalActive,
    /** The terminal fills the window (only while its tab is showing). */
    maximized: terminalActive && terminalMax,
    terminalMax,
    toggleTerminalMax: () => setTerminalMax((m) => !m),
    canTerminal,
    openTerminal,
    toggleTerminal: () => showTerminal(!terminalActive),
    closeTerminal,
  }
}
