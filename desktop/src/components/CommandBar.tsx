import { useState } from 'react'
import {
  CircleStop,
  Columns2,
  Eye,
  EyeOff,
  FolderSync,
  Globe,
  KeyRound,
  Pause,
  Play,
  PlugZap,
  RefreshCw,
  RotateCw,
  SquareTerminal,
  Unplug,
} from 'lucide-react'
import type { ConnectionInfo, MenuAction } from '../shared/types'
import { mod } from '../platform'
import { IconButton } from './ui'

/** Address field + password for quickconnect, then the connection, queue and view buttons. */
export function CommandBar(props: {
  connection: ConnectionInfo
  processing: boolean
  transferring: boolean
  compare: boolean
  syncing: boolean
  showHidden: boolean
  terminalActive: boolean
  /** Resolves to whether the connection was made. */
  onQuickConnect: (address: string, password: string) => Promise<boolean>
  onAction: (action: MenuAction) => void
}) {
  const { connection: conn, processing, onAction } = props
  const [quick, setQuick] = useState({ address: '', password: '' })

  return (
    <header className="commandbar">
      <form
        className="address"
        onSubmit={(e) => {
          e.preventDefault()
          // Not kept once it has done its work; after a failure it stays for another try.
          void props.onQuickConnect(quick.address, quick.password).then((ok) => ok && setQuick((q) => ({ ...q, password: '' })))
        }}
      >
        <label className="address-field">
          <Globe size={15} />
          <input
            aria-label="Server address"
            placeholder="sftp://user@host:22/path"
            value={quick.address}
            spellCheck={false}
            onChange={(e) => setQuick({ ...quick, address: e.target.value })}
          />
        </label>
        <label className="password-field">
          <KeyRound size={15} />
          <input type="password" aria-label="Password" placeholder="Password" value={quick.password} onChange={(e) => setQuick({ ...quick, password: e.target.value })} />
        </label>
        <button type="submit" className="primary" disabled={!quick.address || conn.state === 'connecting'}>
          <PlugZap size={15} /> Connect
        </button>
      </form>
      <div className="group" aria-label="Connection">
        <IconButton icon={RefreshCw} label="Refresh" shortcut="F5" onClick={() => onAction('refresh')} />
        <IconButton icon={RotateCw} label="Reconnect" shortcut={`${mod}R`} disabled={!conn.site || conn.state === 'connecting'} onClick={() => onAction('reconnect')} />
        <IconButton icon={Unplug} label="Disconnect" shortcut={`${mod}D`} disabled={conn.state === 'disconnected'} onClick={() => onAction('disconnect')} />
      </div>
      <div className="group" aria-label="Queue">
        <IconButton icon={processing ? Pause : Play} label={processing ? 'Pause queue' : 'Process queue'} shortcut={`${mod}P`} active={!processing} onClick={() => onAction('toggleQueue')} />
        <IconButton icon={CircleStop} label="Stop all transfers" tint="var(--c-red)" disabled={!props.transferring} onClick={() => onAction('stopAll')} />
      </div>
      <div className="group" aria-label="View">
        <IconButton icon={Columns2} label="Directory comparison" active={props.compare} onClick={() => onAction('toggleCompare')} />
        <IconButton icon={FolderSync} label="Synchronized browsing" active={props.syncing} disabled={conn.state !== 'connected'} onClick={() => onAction('toggleSync')} />
        <IconButton icon={props.showHidden ? Eye : EyeOff} label="Show hidden files" active={props.showHidden} onClick={() => onAction('toggleHidden')} />
        <IconButton icon={SquareTerminal} label="Terminal" shortcut="Ctrl+`" active={props.terminalActive} onClick={() => onAction('toggleTerminal')} />
      </div>
    </header>
  )
}
