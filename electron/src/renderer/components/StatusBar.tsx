import { ArrowLeftRight, ShieldCheck, ShieldOff } from 'lucide-react'
import { effectivePort } from '../../shared/site'
import type { ConnectionInfo } from '../../shared/types'
import { formatSize } from '../../shared/util'

export function StatusBar(props: {
  connection: ConnectionInfo
  syncing: boolean
  processing: boolean
  queue: { pending: number; bytes: number }
}) {
  const { connection: conn, queue } = props
  const site = conn.site
  return (
    <footer className="statusbar">
      <span className={`status-dot ${conn.state === 'connected' && !conn.secure ? 'insecure' : conn.state}`} aria-hidden />
      {conn.state === 'connected' && site ? (
        <span className={conn.secure ? 'secure' : 'insecure'}>
          {conn.secure ? <ShieldCheck size={14} /> : <ShieldOff size={14} />}
          {site.serverProtocol.toUpperCase()} · {site.host}:{effectivePort(site)}
          {!conn.secure && ' · unencrypted'}
        </span>
      ) : (
        <span className="muted">{conn.state === 'connecting' ? 'Connecting…' : 'Not connected'}</span>
      )}
      {props.syncing && <span><ArrowLeftRight size={13} /> Synchronized browsing</span>}
      <span className="spacer" />
      <span>{props.processing ? '' : 'Queue paused · '}{queue.pending ? `${queue.pending} queued · ${formatSize(queue.bytes)}` : 'Queue empty'}</span>
    </footer>
  )
}
