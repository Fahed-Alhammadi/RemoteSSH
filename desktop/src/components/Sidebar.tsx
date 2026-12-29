import { useMemo, useState } from 'react'
import { ChevronsLeft, ChevronsRight, FolderOpen, Plus, Search, Settings, SlidersHorizontal, X } from 'lucide-react'
import type { ConnectionInfo, Site, ThemeMode } from '../shared/types'
import { themes } from './SettingsDialog'
import { siteBadge } from './SiteManager'

/** Two letters that stand for a site in the collapsed sidebar, where its protocol icon would not tell it apart. */
export function initials(name: string): string {
  const words = name.split(/[\s._-]+/).filter(Boolean).map((w) => [...w])
  if (!words.length) return '?'
  return (words[0][0] + (words[1]?.[0] ?? words[0][1] ?? '')).toUpperCase()
}

/** Saved sites, one click to connect, with a search and the theme switch. Collapsed, it is a strip of initials. */
export function Sidebar(props: {
  sites: Site[]
  connection: ConnectionInfo
  collapsed: boolean
  onCollapse: (collapsed: boolean) => void
  theme: ThemeMode
  onTheme: (theme: ThemeMode) => void
  onConnect: (id: string) => void
  onManage: () => void
  onSettings: () => void
}) {
  const { collapsed } = props
  const [query, setQuery] = useState('')
  const groups = useMemo(() => {
    const needle = collapsed ? '' : query.trim().toLowerCase()
    const byFolder = new Map<string, Site[]>()
    for (const s of [...props.sites].sort((a, b) => a.name.localeCompare(b.name))) {
      if (![s.name, s.host, s.user, s.folder].some((v) => v.toLowerCase().includes(needle))) continue
      byFolder.set(s.folder, [...(byFolder.get(s.folder) ?? []), s])
    }
    return [...byFolder.entries()].sort(([a], [b]) => (a === '' ? -1 : b === '' ? 1 : a.localeCompare(b)))
  }, [props.sites, query, collapsed])
  const current = props.connection.site?.id
  const collapseLabel = collapsed ? 'Expand sidebar' : 'Collapse sidebar'
  // Collapsed, one button steps through the themes.
  const theme = themes.find((t) => t.id === props.theme) ?? themes[0]
  const nextTheme = themes[(themes.indexOf(theme) + 1) % themes.length]

  return (
    <aside className={`sidebar${collapsed ? ' collapsed' : ''}`}>
      <div className="sidebar-brand">
        {!collapsed && (
          <>
            <span className="sidebar-logo-frame"><img src="./icon.png" alt="" width={26} height={26} /></span>
            <span className="sidebar-brand-text">
              <span className="sidebar-brand-title">RemoteSSH</span>
              <span className="sidebar-brand-sub">SFTP · FTP · FTPS</span>
            </span>
          </>
        )}
        <button type="button" className="icon-button small" aria-label={collapseLabel} title={collapseLabel} aria-expanded={!collapsed} onClick={() => props.onCollapse(!collapsed)}>
          {collapsed ? <ChevronsRight size={15} /> : <ChevronsLeft size={15} />}
        </button>
      </div>
      <div className="sidebar-head">
        {!collapsed && <h2>Sites</h2>}
        <button type="button" className="icon-button small" aria-label="Site Manager" title="Site Manager" onClick={props.onManage}>
          <SlidersHorizontal size={15} />
        </button>
      </div>
      {!collapsed && props.sites.length > 0 && (
        <label className="sidebar-search">
          <Search size={13} aria-hidden />
          <input
            value={query}
            placeholder="Search sites"
            aria-label="Search saved sites"
            spellCheck={false}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => e.key === 'Escape' && query && (e.stopPropagation(), setQuery(''))}
          />
          {query && <button type="button" onClick={() => setQuery('')} aria-label="Clear search" title="Clear search"><X size={12} /></button>}
        </label>
      )}
      <nav className="site-list" aria-label="Saved sites">
        {props.sites.length === 0 && !collapsed && (
          <div className="sidebar-empty">
            <p>Save the servers you use often and connect with one click.</p>
            <button type="button" className="primary" onClick={props.onManage}><Plus size={14} /> Add a site</button>
          </div>
        )}
        {props.sites.length > 0 && groups.length === 0 && <div className="sidebar-empty">No site matches “{query.trim()}”.</div>}
        {groups.map(([folder, sites]) => (
          <div key={folder} className="site-group" role="group" aria-label={folder || undefined}>
            {folder && !collapsed && <div className="site-folder"><FolderOpen size={12} /> {folder}</div>}
            {sites.map((s) => {
              const { icon: Icon, tone } = siteBadge(s)
              const active = s.id === current && props.connection.state !== 'disconnected'
              return (
                <button
                  key={s.id}
                  type="button"
                  className={`site-item${active ? ' active' : ''}${folder ? ' nested' : ''}`}
                  disabled={!s.host}
                  aria-label={collapsed ? s.name : undefined}
                  title={s.host ? `Connect to ${s.name}${collapsed ? ` (${s.host})` : ''}` : 'This site has no host name'}
                  aria-current={active ? 'true' : undefined}
                  onClick={() => props.onConnect(s.id)}
                >
                  <span className={`squircle ${tone}${collapsed ? ' initials' : ''}`} aria-hidden>
                    {collapsed ? initials(s.name || s.host) : <Icon size={14} strokeWidth={2} />}
                  </span>
                  {!collapsed && (
                    <span className="site-text">
                      <span className="site-name">{s.name}</span>
                      <span className="site-host">{s.user ? `${s.user}@` : ''}{s.host}</span>
                    </span>
                  )}
                  {active && <span className={`status-dot ${props.connection.state}`} role="img" aria-label={props.connection.state === 'connected' ? 'Connected' : 'Connecting'} />}
                </button>
              )
            })}
          </div>
        ))}
      </nav>
      <div className="sidebar-foot">
        {collapsed ? (
          <button type="button" className="icon-button" aria-label={`Appearance: ${theme.label}. Switch to ${nextTheme.label}`} title={`Appearance: ${theme.label}`} onClick={() => props.onTheme(nextTheme.id)}>
            <theme.icon size={15} />
          </button>
        ) : (
          <div className="theme-dock" role="radiogroup" aria-label="Appearance">
            {themes.map((t) => (
              <button key={t.id} type="button" role="radio" aria-checked={t.id === theme.id} className={t.id === theme.id ? 'active' : ''} onClick={() => props.onTheme(t.id)}>
                <t.icon size={13} /> {t.label}
              </button>
            ))}
          </div>
        )}
        <button type="button" className="sidebar-link" aria-label="Settings" title={collapsed ? 'Settings' : undefined} onClick={props.onSettings}>
          <Settings size={15} /> {!collapsed && 'Settings'}
        </button>
      </div>
    </aside>
  )
}
