import { Plug, Plus, RefreshCw, SquareTerminal } from 'lucide-react'
import { displayAddress } from '../../shared/site'
import type { ConnectionInfo } from '../../shared/types'

/** Shown in the remote pane while there is no listing. */
export function NotConnected(props: { connection: ConnectionInfo; hasSites: boolean; onAddSite: () => void }) {
  const { connection: conn } = props
  const connecting = conn.state === 'connecting'
  return (
    <div className="unavailable">
      <div className="empty-icon">{connecting ? <RefreshCw size={26} className="spin" /> : <Plug size={26} />}</div>
      <h3>{connecting ? 'Connecting…' : 'Not connected'}</h3>
      <p>{connecting ? displayAddress(conn.site!) : 'Pick a site on the left, or type an address above.'}</p>
      {conn.state === 'disconnected' && !props.hasSites && (
        <button type="button" className="primary" onClick={props.onAddSite}><Plus size={15} /> Add a site</button>
      )}
    </div>
  )
}

/** The Terminal tab before a shell exists: what is needed, or an Open Terminal button. */
export function TerminalPlaceholder(props: { canTerminal: boolean; connected: boolean; onOpen: () => void }) {
  return (
    <div className="term-panel term-empty">
      <SquareTerminal size={24} />
      <p>
        {props.canTerminal
          ? 'Open a shell on the server, in the folder you are viewing.'
          : props.connected
            ? 'The terminal needs an SFTP (SSH) site. FTP servers do not offer a shell.'
            : 'Connect to an SFTP site to open a terminal on the server.'}
      </p>
      {props.canTerminal && (
        <button type="button" className="primary" onClick={props.onOpen}>
          <SquareTerminal size={14} /> Open Terminal
        </button>
      )}
    </div>
  )
}
