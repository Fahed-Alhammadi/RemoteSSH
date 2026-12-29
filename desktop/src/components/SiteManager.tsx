import { useMemo, useState } from 'react'
import {
  ArrowDownUp,
  Copy,
  FileDown,
  FileUp,
  Folder,
  FolderOpen,
  Lock,
  Plug,
  Plus,
  Server,
  Trash2,
  type LucideIcon,
} from 'lucide-react'
import { makeSite, newID } from '../shared/site'
import type { FTPEncryption, LogonType, ServerProtocol, Site, SitesState } from '../shared/types'
import { errorMessage } from '../shared/util'
import { api } from '../api'
import { ContextMenu, Modal } from './ui'

const protocolLabels: Record<ServerProtocol, string> = {
  sftp: 'SFTP – SSH File Transfer Protocol',
  ftp: 'FTP – File Transfer Protocol',
}
const encryptionLabels: Record<FTPEncryption, string> = {
  explicitIfAvailable: 'Use explicit FTP over TLS if available',
  requireExplicit: 'Require explicit FTP over TLS',
  requireImplicit: 'Require implicit FTP over TLS',
  plain: 'Only use plain FTP (insecure)',
}
const logonLabels: Record<LogonType, string> = {
  anonymous: 'Anonymous',
  normal: 'Normal',
  askForPassword: 'Ask for password',
  keyFile: 'Key file',
}

/** The site's badge: green for SFTP, blue for FTP with TLS, orange for plain FTP. */
export function siteBadge(site: Site): { icon: LucideIcon; tone: string } {
  if (site.serverProtocol === 'sftp') return { icon: Lock, tone: 'squircle-sftp' }
  return { icon: Server, tone: site.encryption === 'plain' ? 'squircle-ftp' : 'squircle-ftps' }
}

/** "Work/Prod" from "/Work//Prod/". */
const cleanFolder = (folder: string) => folder.split('/').map((p) => p.trim()).filter(Boolean).join('/')

export function SiteManager(props: {
  initial: SitesState
  onClose: () => void
  onSaved: (state: SitesState) => void
  onConnect: (id: string) => void
  onError: (message: string) => void
}) {
  const [sites, setSites] = useState<Site[]>(props.initial.sites)
  const [stored, setStored] = useState(new Set(props.initial.withPassword))
  const [passwords, setPasswords] = useState<Record<string, string | null>>({})
  const [selectedID, setSelectedID] = useState<string | null>(props.initial.sites[0]?.id ?? null)
  const [tab, setTab] = useState<'general' | 'advanced'>('general')
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null)
  const [error, setError] = useState('')
  const canStore = props.initial.canStorePasswords
  const site = sites.find((s) => s.id === selectedID) ?? null

  const tree = useMemo(() => {
    const folders = new Map<string, Site[]>()
    for (const s of [...sites].sort((a, b) => a.name.localeCompare(b.name))) {
      const list = folders.get(s.folder) ?? []
      list.push(s)
      folders.set(s.folder, list)
    }
    return [...folders.entries()].sort(([a], [b]) => (a === '' ? -1 : b === '' ? 1 : a.localeCompare(b)))
  }, [sites])

  const update = (patch: Partial<Site>) => site && setSites((all) => all.map((s) => (s.id === site.id ? { ...s, ...patch } : s)))

  /** FTP has no key files and SFTP no anonymous logon; switching protocol must not keep a logon type the form cannot show. */
  function setProtocol(protocol: ServerProtocol) {
    if (!site) return
    const invalid = protocol === 'sftp' ? site.logonType === 'anonymous' : site.logonType === 'keyFile'
    update({ serverProtocol: protocol, ...(invalid ? { logonType: 'normal' as LogonType } : {}) })
  }

  /** Up/Down move through the site list, Enter connects. */
  function treeKey(e: React.KeyboardEvent) {
    const ordered = tree.flatMap(([, list]) => list)
    const i = ordered.findIndex((s) => s.id === selectedID)
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault()
      const next = ordered[Math.max(0, Math.min(ordered.length - 1, i + (e.key === 'ArrowDown' ? 1 : -1)))]
      if (next) setSelectedID(next.id)
    } else if (e.key === 'Enter' && site?.host) {
      e.preventDefault()
      void (async () => (await save()) && props.onConnect(site.id))()
    }
  }

  async function save(): Promise<boolean> {
    const clean = sites.map((s) => ({ ...s, folder: cleanFolder(s.folder) }))
    setError('')
    try {
      const state = await api.saveSites({ sites: clean, passwords })
      setSites(clean)
      setStored(new Set(state.withPassword))
      setPasswords({})
      props.onSaved(state)
      return true
    } catch (e) {
      props.onError(errorMessage(e))
      setError(`The sites could not be saved: ${errorMessage(e)}`)
      return false
    }
  }

  function add(fields: Partial<Site> = {}) {
    const s = makeSite({ folder: site?.folder ?? '', ...fields })
    setSites((all) => [...all, s])
    setSelectedID(s.id)
    setTab('general')
  }

  async function importExport(kind: 'import' | 'export') {
    if (!(await save())) return
    try {
      if (kind === 'export') return await api.exportSites()
      const state = await api.importSites()
      if (!state) return
      setSites(state.sites)
      setStored(new Set(state.withPassword))
      props.onSaved(state)
    } catch (e) {
      setError(errorMessage(e))
      props.onError(errorMessage(e))
    }
  }

  /** `undefined`: nothing typed, so what is saved stays; `null`: the saved password is removed. */
  function setPassword(value: string | null | undefined) {
    if (!site) return
    setPasswords(({ [site.id]: _, ...others }) => (value === undefined ? others : { ...others, [site.id]: value }))
  }

  const folders = [...new Set(sites.map((s) => s.folder).filter(Boolean))].sort()
  const passwordValue = site ? (passwords[site.id] ?? '') : ''
  const hasStored = site ? stored.has(site.id) && passwords[site.id] !== null : false

  return (
    <Modal title="Site Manager" icon={Server} onClose={props.onClose} closeOnBackdrop={false} width={860}
      footer={<>
        <button type="button" aria-haspopup="menu" onClick={(e) => {
          // From the button itself, so it also works from the keyboard (no pointer position).
          const r = e.currentTarget.getBoundingClientRect()
          setMenu({ x: r.left, y: r.top - 76 })
        }}><ArrowDownUp size={15} /> Import / Export</button>
        <span className="spacer" />
        <button type="button" onClick={props.onClose}>Cancel</button>
        <button type="button" onClick={async () => (await save()) && props.onClose()}>Save</button>
        <button type="button" className="primary" disabled={!site?.host}
          onClick={async () => site && (await save()) && props.onConnect(site.id)}><Plug size={15} /> Connect</button>
      </>}>
      {error && <p className="warning" role="alert">{error}</p>}
      <div className="site-manager">
        <aside>
          <div className="segmented">
            <button type="button" onClick={() => add()} title="New site"><Plus size={15} /> New</button>
            <button type="button" disabled={!site} title="Duplicate site" aria-label="Duplicate site" onClick={() => site && add({ ...site, id: newID(), name: `${site.name} copy` })}><Copy size={15} /></button>
            <button type="button" disabled={!site} title="Delete site" aria-label="Delete site" className="danger"
              onClick={() => {
                if (!site) return
                setSites((all) => all.filter((s) => s.id !== site.id))
                setSelectedID(null)
              }}><Trash2 size={15} /></button>
          </div>
          <div className="site-tree" role="tree" aria-label="Sites" tabIndex={0} onKeyDown={treeKey}
            aria-activedescendant={selectedID ? `site-${selectedID}` : undefined}>
            {tree.length === 0 && <div className="empty">No sites yet</div>}
            {tree.map(([folder, list]) => (
              <div key={folder} role="group">
                {folder && <div className="tree-folder"><FolderOpen size={14} /> {folder}</div>}
                {list.map((s) => {
                  const { icon: Icon, tone } = siteBadge(s)
                  return (
                    <div key={s.id} id={`site-${s.id}`} role="treeitem" aria-selected={s.id === selectedID}
                      className={`tree-site${s.id === selectedID ? ' selected' : ''}${folder ? ' nested' : ''}`}
                      onClick={() => setSelectedID(s.id)}
                      onDoubleClick={async () => s.host && (await save()) && props.onConnect(s.id)}>
                      <span className={`squircle sm ${tone}`} aria-hidden><Icon size={12} strokeWidth={2} /></span>
                      <span>{s.name || 'Unnamed site'}</span>
                    </div>
                  )
                })}
              </div>
            ))}
          </div>
        </aside>
        {site ? (
          <div className="site-form">
            <div className="tabs small" role="tablist" aria-label="Site settings">
              <button type="button" role="tab" aria-selected={tab === 'general'} className={tab === 'general' ? 'active' : ''} onClick={() => setTab('general')}>General</button>
              <button type="button" role="tab" aria-selected={tab === 'advanced'} className={tab === 'advanced' ? 'active' : ''} onClick={() => setTab('advanced')}>Advanced</button>
            </div>
            {tab === 'general' ? (
              <div className="form-grid">
                <label htmlFor="site-name">Name</label>
                <input id="site-name" value={site.name} onChange={(e) => update({ name: e.target.value })} />
                <label htmlFor="site-folder">Folder</label>
                <input id="site-folder" value={site.folder} list="site-folders" placeholder="None" onChange={(e) => update({ folder: e.target.value })} onBlur={(e) => update({ folder: cleanFolder(e.target.value) })} />
                <datalist id="site-folders">{folders.map((f) => <option key={f} value={f} />)}</datalist>
                <label htmlFor="site-protocol">Protocol</label>
                <select id="site-protocol" value={site.serverProtocol} onChange={(e) => setProtocol(e.target.value as ServerProtocol)}>
                  {Object.entries(protocolLabels).map(([k, v]) => <option key={k} value={k}>{v}</option>)}
                </select>
                <label htmlFor="site-host">Host</label>
                <div className="host-port">
                  <input id="site-host" value={site.host} placeholder="example.com" spellCheck={false} onChange={(e) => update({ host: e.target.value.trim() })} />
                  <input value={site.port || ''} placeholder={site.serverProtocol === 'sftp' ? '22' : site.encryption === 'requireImplicit' ? '990' : '21'}
                    aria-label="Port" inputMode="numeric" onChange={(e) => {
                      const port = Number(e.target.value.replace(/\D/g, ''))
                      if (port <= 65535) update({ port })
                    }} />
                </div>
                {site.serverProtocol === 'ftp' && (<>
                  <label htmlFor="site-encryption">Encryption</label>
                  <select id="site-encryption" value={site.encryption} onChange={(e) => update({ encryption: e.target.value as FTPEncryption })}>
                    {Object.entries(encryptionLabels).map(([k, v]) => <option key={k} value={k}>{v}</option>)}
                  </select>
                </>)}
                <label htmlFor="site-logon">Logon type</label>
                <select id="site-logon" value={site.logonType} onChange={(e) => update({ logonType: e.target.value as LogonType })}>
                  {Object.entries(logonLabels)
                    .filter(([k]) => (site.serverProtocol === 'sftp' ? k !== 'anonymous' : k !== 'keyFile'))
                    .map(([k, v]) => <option key={k} value={k}>{v}</option>)}
                </select>
                {site.logonType !== 'anonymous' && (<>
                  <label htmlFor="site-user">User</label>
                  <input id="site-user" value={site.user} spellCheck={false} onChange={(e) => update({ user: e.target.value })} />
                </>)}
                {site.logonType === 'normal' && (<>
                  <label htmlFor="site-password">Password</label>
                  <div className="stack">
                    <div className="host-port">
                      <input id="site-password" type="password" value={passwordValue} disabled={!canStore}
                        placeholder={!canStore ? 'Asked when connecting' : hasStored ? '•••••••• (saved)' : ''}
                        onChange={(e) => setPassword(e.target.value || undefined)} />
                      {hasStored && !passwordValue && <button type="button" title="Remove the saved password" onClick={() => setPassword(null)}>Remove</button>}
                    </div>
                    {!canStore && <small className="muted">No secure password storage (keyring) is available on this system.</small>}
                  </div>
                </>)}
                {site.logonType === 'keyFile' && (<>
                  <label htmlFor="site-key">Key file</label>
                  <div className="host-port">
                    <input id="site-key" value={site.keyFilePath} placeholder="~/.ssh/id_ed25519" spellCheck={false} onChange={(e) => update({ keyFilePath: e.target.value })} />
                    <button type="button" onClick={async () => {
                      const p = await api.chooseKeyFile()
                      if (p) update({ keyFilePath: p })
                    }}>Browse…</button>
                  </div>
                </>)}
                <label htmlFor="site-comments">Comments</label>
                <textarea id="site-comments" rows={3} value={site.comments} onChange={(e) => update({ comments: e.target.value })} />
              </div>
            ) : (
              <div className="form-grid">
                <label htmlFor="site-local-dir">Default local directory</label>
                <div className="host-port">
                  <input id="site-local-dir" value={site.defaultLocalDirectory} spellCheck={false} onChange={(e) => update({ defaultLocalDirectory: e.target.value })} />
                  <button type="button" onClick={async () => {
                    const p = await api.chooseFolder()
                    if (p) update({ defaultLocalDirectory: p })
                  }} aria-label="Choose default local directory" title="Choose folder"><Folder size={15} /></button>
                </div>
                <label htmlFor="site-remote-dir">Default remote directory</label>
                <input id="site-remote-dir" value={site.defaultRemoteDirectory} placeholder="/" spellCheck={false} onChange={(e) => update({ defaultRemoteDirectory: e.target.value })} />
                {site.serverProtocol === 'ftp' && (<>
                  <label htmlFor="site-mode">Transfer mode</label>
                  <select id="site-mode" value="passive" disabled title="This version always uses passive mode">
                    <option value="passive">Passive</option>
                  </select>
                  <span className="form-label">Certificate</span>
                  <label className="check">
                    <input type="checkbox" checked={site.trustInvalidCertificate} onChange={(e) => update({ trustInvalidCertificate: e.target.checked })} />
                    Trust the certificate I accepted for this server, even if it cannot be verified
                  </label>
                </>)}
              </div>
            )}
          </div>
        ) : (
          <div className="site-form empty">Select a site or create a new one.</div>
        )}
      </div>
      {menu && (
        <ContextMenu x={menu.x} y={menu.y} onClose={() => setMenu(null)} items={[
          { label: 'Import from RemoteSSH…', icon: FileDown, onClick: () => void importExport('import') },
          { label: 'Export Sites…', icon: FileUp, onClick: () => void importExport('export'), disabled: !sites.length },
        ]} />
      )}
    </Modal>
  )
}
