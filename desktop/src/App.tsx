import { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState } from 'react'
import {
  Copy,
  Download,
  FileInput,
  FilePen,
  FolderOpen,
  FolderPlus,
  HardDrive,
  KeyRound,
  Laptop,
  Maximize2,
  Minimize2,
  Pencil,
  RefreshCw,
  RotateCw,
  Server,
  SquareTerminal,
  Trash2,
  Upload,
  X,
} from 'lucide-react'
import type { ConnectResult } from './shared/api'
import { displayAddress } from './shared/site'
import type { AppSettings, ConnectionInfo, FileEntry, LocalListing, LogLine, MenuAction, OpenedSites, PromptRequest, RemoteListing, SitesState } from './shared/types'
import { errorMessage, RemotePath } from './shared/util'
import { api } from './api'
import { AboutDialog } from './components/AboutDialog'
import { CommandBar } from './components/CommandBar'
import { FilePane, type DragPayload } from './components/FilePane'
import { Dock } from './components/LogQueue'
import { NotConnected, TerminalPlaceholder } from './components/Placeholders'
import { SettingsDialog } from './components/SettingsDialog'
import { Sidebar } from './components/Sidebar'
import { SiteManager } from './components/SiteManager'
import { StatusBar } from './components/StatusBar'
import { dialogOpen, IconButton, type MenuEntry } from './components/ui'
import { compareListings, keepListed, subPath } from './listing'
import { logStore } from './logStore'
import { joinLocal, revealLabel, sep, trashName } from './platform'
import { menuShortcut } from './shortcuts'
import { usePrompts } from './usePrompts'
import { useDock } from './useDock'
import { useQueue } from './useQueue'

// xterm is large, so it loads with the first terminal.
const TerminalView = lazy(() => import('./components/TerminalView').then((m) => ({ default: m.TerminalView })))

/** The question before a site list opened from the desktop is imported. */
function importRequest({ file, sites, passwords }: OpenedSites): PromptRequest {
  const what = `${sites} site${sites === 1 ? '' : 's'}${passwords ? ' and saved passwords' : ''}`
  return {
    kind: 'confirm',
    title: 'Import sites?',
    message: `“${file}” holds ${what}. Import only files you trust.`,
    confirm: 'Import',
  }
}

export function App() {
  const [sites, setSites] = useState<SitesState>({ sites: [], withPassword: [], canStorePasswords: true })
  const [settings, setSettings] = useState<AppSettings | null>(null)
  const [conn, setConn] = useState<ConnectionInfo>({ state: 'disconnected', site: null, secure: false })
  const [local, setLocal] = useState<LocalListing | null>(null)
  const [remote, setRemote] = useState<RemoteListing | null>(null)
  const [remoteLoading, setRemoteLoading] = useState(false)
  const [localSel, setLocalSel] = useState<Set<string>>(new Set())
  const [remoteSel, setRemoteSel] = useState<Set<string>>(new Set())
  const [dialog, setDialog] = useState<'sites' | 'settings' | 'about' | null>(null)
  const [compare, setCompare] = useState(true)
  const [syncBase, setSyncBase] = useState<{ local: string; remote: string } | null>(null)
  const localLogID = useRef(0)
  /** Each listing request takes a number; a reply that is no longer the latest is dropped (fast clicking, slow servers). */
  const localSeq = useRef(0)
  const remoteSeq = useRef(0)

  const connected = conn.state === 'connected'

  // MARK: Messages and prompts

  const addLog = useCallback((kind: LogLine['kind'], text: string) => {
    logStore.append([{ id: -++localLogID.current, time: Date.now(), kind, text }])
  }, [])
  const fail = useCallback((e: unknown) => addLog('error', errorMessage(e)), [addLog])

  const { ask, dialog: promptDialog } = usePrompts()
  const queue = useQueue()
  const dock = useDock(connected && conn.site?.serverProtocol === 'sftp' ? conn.site : null, remote?.path ?? null, (m) => addLog('error', m))

  // The newest state, for callbacks that finish later (refresh after a slow delete, transfer-done refresh).
  const latest = useRef({ local, remote, remoteLoading, connected: conn.state === 'connected' })
  latest.current = { local, remote, remoteLoading, connected: conn.state === 'connected' }

  // MARK: Startup and events

  const navigateLocal = useCallback(async (path: string) => {
    const seq = ++localSeq.current
    try {
      const listing = await api.listLocal(path)
      if (seq !== localSeq.current) return null
      const samePath = latest.current.local?.path === listing.path
      setLocal(listing)
      setLocalSel((sel) => (samePath ? keepListed(sel, listing.entries) : new Set()))
      return listing
    } catch (e) {
      if (seq === localSeq.current) fail(e)
      return null
    }
  }, [fail])

  useEffect(() => {
    void api.getSites().then(setSites)
    void api.getSettings().then((s) => {
      setSettings(s)
      setCompare(s.showDirectoryComparison)
    })
    void api.homeDir().then(navigateLocal)
    const offs = [
      api.onLog((lines) => logStore.append(lines)),
      api.onConnection(setConn),
      api.onSitesChanged(setSites),
    ]
    return () => offs.forEach((off) => off())
  }, [navigateLocal])

  // MARK: Remote navigation

  /** Resolves to false when the folder could not be listed (true also when a newer request took over). */
  const navigateRemote = useCallback(async (path: string, sync = true) => {
    const seq = ++remoteSeq.current
    setRemoteLoading(true)
    try {
      const listing = await api.listRemote(path)
      if (seq !== remoteSeq.current) return true
      const samePath = latest.current.remote?.path === listing.path
      setRemote(listing)
      setRemoteSel((sel) => (samePath ? keepListed(sel, listing.entries) : new Set()))
      const rel = sync && syncBase ? subPath(syncBase.remote, listing.path, '/') : null
      if (syncBase && rel) void navigateLocal(rel.reduce(joinLocal, syncBase.local))
      return true
    } catch {
      return seq !== remoteSeq.current
    } finally {
      if (seq === remoteSeq.current) setRemoteLoading(false)
    }
  }, [syncBase, navigateLocal])

  const goLocal = useCallback(async (path: string, sync = true) => {
    const listing = await navigateLocal(path)
    const rel = listing && sync && syncBase && connected ? subPath(syncBase.local, listing.path, sep) : null
    if (syncBase && rel) void navigateRemote(rel.reduce(RemotePath.join, syncBase.remote), false)
    return listing != null
  }, [navigateLocal, navigateRemote, syncBase, connected])

  const applyConnect = useCallback((result: ConnectResult) => {
    setConn(result.connection)
    setRemote(result.remote)
    setRemoteSel(new Set())
    setSyncBase(null)
    if (result.localPath) void navigateLocal(result.localPath)
  }, [navigateLocal])

  const connect = useCallback(async (run: () => Promise<ConnectResult>) => {
    // Listings still on their way from the previous connection must not replace the new one.
    remoteSeq.current++
    setRemoteLoading(false)
    setRemote(null)
    try {
      applyConnect(await run())
      return true
    } catch {
      return false // Already in the message log.
    }
  }, [applyConnect])

  // The connection is gone (disconnected here or by the server): nothing of it may still arrive or stay in step.
  useEffect(() => {
    if (conn.state !== 'disconnected') return
    remoteSeq.current++
    setRemoteLoading(false)
    setRemoteSel(new Set())
    setSyncBase(null)
  }, [conn.state])

  // Refresh panes when transfers land in the visible folder.
  useEffect(() => {
    const timers = new Map<string, number>()
    const off = api.onRefresh((pane, dir) => {
      const cur = latest.current
      const visible = pane === 'local' ? cur.local?.path === dir : cur.remote?.path === dir
      if (!visible || timers.has(pane)) return
      timers.set(pane, window.setTimeout(() => {
        timers.delete(pane)
        const now = latest.current
        if (pane === 'local' && now.local) {
          const seq = localSeq.current
          void api.listLocal(now.local.path).then((l) => seq === localSeq.current && setLocal(l)).catch(() => undefined)
        } else if (pane === 'remote' && now.remote && !now.remoteLoading) {
          const seq = remoteSeq.current
          void api.listRemote(now.remote.path).then((l) => seq === remoteSeq.current && setRemote(l)).catch(() => undefined)
        }
      }, 400))
    })
    return () => {
      off()
      timers.forEach((t) => clearTimeout(t))
    }
  }, [])

  // MARK: Actions

  // These read the newest state, so a refresh at the end of a slow operation reloads the folder now in view.
  const refreshLocal = () => {
    const path = latest.current.local?.path
    if (path != null) void navigateLocal(path)
  }
  const refreshRemote = () => {
    const { remote: current, connected: online } = latest.current
    if (current && online) void navigateRemote(current.path, false)
  }

  const upload = (paths: string[], remoteDir = remote?.path) => {
    if (!connected || !remoteDir) return addLog('error', 'Connect to a server first.')
    api.upload(paths, remoteDir).catch(fail)
  }
  const download = (entries: FileEntry[], remoteDir = remote?.path, localDir = local?.path) => {
    if (!connected || !remoteDir) return
    if (!localDir) return addLog('error', 'Open a drive or folder on the left first.')
    api.download(entries, remoteDir, localDir).catch(fail)
  }

  const openLocal = (entry: FileEntry) => {
    if (!local) return
    if (entry.isDirectory) void goLocal(joinLocal(local.path, entry.name))
    else if (connected) upload([joinLocal(local.path, entry.name)])
    else api.localOpen(local.path, [entry.name]).catch(fail)
  }

  const openRemote = async (entry: FileEntry) => {
    if (!remote) return
    const target = RemotePath.join(remote.path, entry.name)
    if (entry.isDirectory) void navigateRemote(target)
    else if (entry.isLink && (await navigateRemote(target))) return
    else download([entry])
  }

  const remoteDelete = async (entries: FileEntry[]) => {
    if (!remote || !entries.length) return
    const folders = entries.some((e) => e.isDirectory && !e.isLink)
    const ok = await ask<boolean>({
      kind: 'confirm',
      title: 'Delete from server',
      message:
        (entries.length === 1 ? `Delete “${entries[0].name}” from the server?` : `Delete ${entries.length} items from the server?`) +
        (folders ? ' Folders are deleted with everything in them.' : '') +
        ' This cannot be undone.',
      confirm: 'Delete',
      destructive: true,
    }, Trash2)
    if (!ok) return
    await api.remoteDelete(remote.path, entries).catch(() => undefined)
    refreshRemote()
  }

  const localDelete = async (entries: FileEntry[]) => {
    if (!local || !entries.length) return
    const ok = await ask<boolean>({
      kind: 'confirm',
      title: `Move to ${trashName.toLowerCase()}`,
      message: entries.length === 1 ? `Move “${entries[0].name}” to the ${trashName}?` : `Move ${entries.length} items to the ${trashName}?`,
      confirm: `Move to ${trashName}`,
      destructive: true,
    }, Trash2)
    if (!ok) return
    await api.localTrash(local.path, entries.map((e) => e.name)).catch(fail)
    refreshLocal()
  }

  const rename = async (side: 'local' | 'remote', entry: FileEntry) => {
    const dir = side === 'local' ? local?.path : remote?.path
    if (dir == null) return
    const name = await ask<string | null>({ kind: 'text', title: 'Rename', message: `New name for “${entry.name}”:`, initial: entry.name }, Pencil)
    if (!name || name === entry.name) return
    try {
      if (side === 'local') await api.localRename(dir, entry.name, name)
      else await api.remoteRename(dir, entry.name, name)
    } catch (e) {
      if (side === 'local') fail(e)
    }
    if (side === 'local') refreshLocal()
    else refreshRemote()
  }

  const mkdir = async (side: 'local' | 'remote') => {
    const dir = side === 'local' ? local?.path : remote?.path
    if (dir == null || dir === '') return
    const name = await ask<string | null>({ kind: 'text', title: 'Create directory', message: 'Name of the new directory:', initial: 'New directory' }, FolderPlus)
    if (!name) return
    try {
      if (side === 'local') await api.localMkdir(dir, name)
      else await api.remoteMkdir(dir, name)
    } catch (e) {
      if (side === 'local') fail(e)
      return
    }
    if (side === 'local') refreshLocal()
    else refreshRemote()
  }

  const customCommand = async () => {
    if (!connected) return
    const cmd = await ask<string | null>({ kind: 'text', title: 'Enter custom command', message: 'Command to send to the server (FTP only):', initial: '' }, SquareTerminal)
    if (!cmd) return
    api.rawCommand(cmd).then((r) => addLog('response', r)).catch(() => undefined)
  }

  const toggleSync = () => {
    if (syncBase) setSyncBase(null)
    else if (connected && local && remote) setSyncBase({ local: local.path, remote: remote.path })
  }

  const changeSettings = (change: (s: AppSettings) => Partial<AppSettings>) => {
    if (!settings) return
    const next = { ...settings, ...change(settings) }
    setSettings(next)
    api.saveSettings(next).catch(fail)
  }

  const openSites = () => {
    setDialog('sites')
    void api.getSites().then(setSites).catch(fail)
  }

  const runMenu = useRef<(a: MenuAction) => void>(() => undefined)
  runMenu.current = (action: MenuAction) => {
    if (dialogOpen()) return
    switch (action) {
      // The keyring may have been locked before: ask again whether passwords can be saved.
      case 'siteManager': return openSites()
      case 'settings': return setDialog('settings')
      case 'about': return setDialog('about')
      case 'importSites': return void api.importSites().then((s) => s && setSites(s)).catch(fail)
      case 'exportSites': return void api.exportSites().catch(fail)
      case 'reconnect': return void connect(() => api.reconnect())
      case 'disconnect': return void api.disconnect().then(() => (setRemote(null), setSyncBase(null)))
      case 'refresh': refreshLocal(); refreshRemote(); return
      case 'customCommand': return void customCommand()
      case 'toggleQueue': return void api.setProcessing(!queue.processing)
      case 'stopAll': return void api.stopAll()
      case 'clearFinished': return void api.clearFinished()
      case 'toggleHidden':
        return changeSettings((s) => ({ showHiddenFiles: !s.showHiddenFiles }))
      case 'toggleCompare': return setCompare((c) => !c)
      case 'toggleSync': return toggleSync()
      case 'toggleLog': return dock.toggleLog()
      case 'toggleTerminal': return dock.toggleTerminal()
    }
  }
  useEffect(() => api.onMenu((a) => runMenu.current(a)), [])

  // Site lists opened from the desktop, one question each. Not while a window of ours is open: the Site Manager would
  // save its own list over the imported sites. They wait, and are asked about when it closes.
  const askingOpened = useRef(false)
  const askOpened = useCallback(async () => {
    if (askingOpened.current) return
    askingOpened.current = true
    try {
      // More than ever wait (`opened.rs`), so that an error can never repeat for ever.
      for (let i = 0; i < 50; i++) {
        try {
          const opened = await api.openedSites()
          if (!opened) return
          const imported = await api.importOpened(await ask<boolean>(importRequest(opened), FileInput))
          if (imported) setSites(imported)
        } catch (e) {
          fail(e)
        }
      }
    } finally {
      askingOpened.current = false
    }
  }, [ask, fail])
  useEffect(() => {
    if (dialog) return
    void askOpened()
    return api.onOpened(() => void askOpened())
  }, [dialog, askOpened])
  // Menu shortcuts are handled here on Windows/Linux (a native accelerator would take Ctrl+D, Ctrl+R... from
  // the terminal), after the terminal had its chance; Ctrl+` everywhere. See `shortcuts.ts`.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const action = menuShortcut(e, api.platform)
      if (!action) return
      e.preventDefault()
      runMenu.current(action)
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [])

  // MARK: Derived state

  const comparison = useMemo(
    () => (compare && connected && local && remote ? compareListings(local.entries, remote.entries) : null),
    [compare, connected, local, remote],
  )

  const siteName = useCallback(
    (id: string) => sites.sites.find((s) => s.id === id)?.name ?? (conn.site?.id === id ? conn.site.host : 'Quickconnect'),
    [sites, conn.site],
  )

  // MARK: Menus

  const localMenu = (entries: FileEntry[]): MenuEntry[] => [
    { label: 'Upload', icon: Upload, disabled: !connected || !entries.length, onClick: () => local && upload(entries.map((e) => joinLocal(local.path, e.name))) },
    { label: 'Open', icon: FolderOpen, disabled: !entries.length, onClick: () => local && api.localOpen(local.path, entries.map((e) => e.name)).catch(fail) },
    { label: revealLabel, icon: HardDrive, onClick: () => local && api.localReveal(local.path, entries.map((e) => e.name)).catch(fail) },
    'separator',
    { label: 'Create Directory…', icon: FolderPlus, disabled: local?.path === '', onClick: () => void mkdir('local') },
    { label: 'Rename…', icon: Pencil, disabled: entries.length !== 1, onClick: () => void rename('local', entries[0]) },
    { label: `Move to ${trashName}`, icon: Trash2, danger: true, disabled: !entries.length, onClick: () => void localDelete(entries) },
    'separator',
    { label: 'Refresh', icon: RefreshCw, onClick: refreshLocal },
  ]

  const remoteMenu = (entries: FileEntry[]): MenuEntry[] => [
    { label: 'Download', icon: Download, disabled: !entries.length, onClick: () => download(entries) },
    { label: 'View / Edit', icon: FilePen, disabled: entries.length !== 1 || entries[0].isDirectory, onClick: () => remote && api.viewEdit(remote.path, entries[0]).catch(() => undefined) },
    'separator',
    { label: 'Create Directory…', icon: FolderPlus, onClick: () => void mkdir('remote') },
    { label: 'Rename…', icon: Pencil, disabled: entries.length !== 1, onClick: () => void rename('remote', entries[0]) },
    { label: 'Delete', icon: Trash2, danger: true, disabled: !entries.length, onClick: () => void remoteDelete(entries) },
    { label: 'File Permissions…', icon: KeyRound, disabled: !entries.length, onClick: () => remote && api.remoteChmod(remote.path, entries).then(refreshRemote).catch(() => undefined) },
    'separator',
    {
      label: 'Copy URL',
      icon: Copy,
      disabled: !conn.site,
      onClick: () => {
        if (!conn.site || !remote) return
        const base = displayAddress(conn.site)
        // Encode each segment, so names with "#", "?" or "%" stay part of the path.
        const encode = (p: string) => p.split('/').map(encodeURIComponent).join('/')
        const urls = (entries.length ? entries.map((e) => RemotePath.join(remote.path, e.name)) : [remote.path]).map((p) => base + encode(p))
        navigator.clipboard.writeText(urls.join('\n')).catch(fail)
      },
    },
    {
      label: 'Open Terminal Here',
      icon: SquareTerminal,
      disabled: !dock.canTerminal,
      onClick: () => {
        if (!remote) return
        const folder = entries.length === 1 && entries[0].isDirectory ? RemotePath.join(remote.path, entries[0].name) : remote.path
        dock.openTerminal(folder, true)
      },
    },
    { label: 'Refresh', icon: RefreshCw, onClick: refreshRemote },
  ]

  const onDrop = (side: 'local' | 'remote') => (payload: DragPayload | { osPaths: string[] }, targetDir: string | null) => {
    if (side === 'remote' && remote) {
      const dir = targetDir ? RemotePath.join(remote.path, targetDir) : remote.path
      if ('osPaths' in payload) upload(payload.osPaths, dir)
      else upload(payload.entries.map((e) => joinLocal(payload.dir, e.name)), dir)
    } else if (side === 'local' && local && !('osPaths' in payload)) {
      download(payload.entries, payload.dir, targetDir ? joinLocal(local.path, targetDir) : local.path)
    }
  }

  // MARK: Render

  return (
    <div className={`app${dock.maximized ? ' dock-max' : ''}`}>
      <Sidebar
        sites={sites.sites}
        connection={conn}
        collapsed={settings?.sidebarCollapsed ?? false}
        onCollapse={(sidebarCollapsed) => changeSettings(() => ({ sidebarCollapsed }))}
        theme={settings?.theme ?? 'system'}
        onTheme={(theme) => changeSettings(() => ({ theme }))}
        onConnect={(id) => void connect(() => api.connect(id))}
        onManage={openSites}
        onSettings={() => setDialog('settings')}
      />

      <div className="workspace">
        <CommandBar
          connection={conn}
          processing={queue.processing}
          transferring={queue.items.some((i) => i.status === 'transferring')}
          compare={compare}
          syncing={!!syncBase}
          showHidden={settings?.showHiddenFiles ?? true}
          terminalActive={dock.terminalActive}
          onQuickConnect={(address, password) => connect(() => api.quickConnect(address, '', password, ''))}
          onAction={(a) => runMenu.current(a)}
        />

        <main className="panes">
        <FilePane
          side="local"
          title="Local"
          icon={Laptop}
          path={local?.path ?? ''}
          canGoUp={local?.parent != null}
          entries={local?.entries ?? []}
          showHidden={settings?.showHiddenFiles ?? true}
          comparison={comparison?.local ?? null}
          selection={localSel}
          onSelection={setLocalSel}
          onNavigate={(p) => goLocal(p)}
          onUp={() => local?.parent != null && void goLocal(local.parent)}
          onRefresh={refreshLocal}
          onOpen={openLocal}
          onDrop={onDrop('local')}
          onDelete={(e) => void localDelete(e)}
          onRename={(e) => void rename('local', e)}
          menu={localMenu}
        />
        <FilePane
          side="remote"
          title="Remote"
          icon={Server}
          path={remote?.path ?? ''}
          canGoUp={!!remote && remote.path !== '/'}
          entries={remote?.entries ?? []}
          showHidden={settings?.showHiddenFiles ?? true}
          comparison={comparison?.remote ?? null}
          selection={remoteSel}
          onSelection={setRemoteSel}
          onNavigate={(p) => navigateRemote(p)}
          onUp={() => remote && void navigateRemote(RemotePath.parent(remote.path))}
          onRefresh={refreshRemote}
          onOpen={(e) => void openRemote(e)}
          onDrop={onDrop('remote')}
          onDelete={(e) => void remoteDelete(e)}
          onRename={(e) => void rename('remote', e)}
          menu={remoteMenu}
          loading={remoteLoading}
          showOwner
          placeholder={
            connected && remote ? undefined : (
              <NotConnected connection={conn} hasSites={sites.sites.length > 0} onAddSite={openSites} />
            )
          }
        />
        </main>

        <Dock
          panel={dock.panel}
          open={dock.open}
          maximized={dock.maximized}
          height={dock.height}
          onPanel={dock.selectPanel}
          onOpen={dock.setOpen}
          onResize={dock.setHeight}
          items={queue.items}
          siteName={siteName}
          onRemove={(ids) => void api.removeTransfers(ids)}
          onRetry={(ids) => void api.retryTransfers(ids)}
          terminal={{
            status: dock.terminal ? dock.terminalStatus : null,
            label: dock.terminal?.label ?? '',
            actions: dock.terminal && (
              <>
                <IconButton icon={RotateCw} label="Restart terminal" disabled={!dock.canTerminal} onClick={() => dock.openTerminal(dock.terminal!.dir, false)} />
                <IconButton icon={dock.terminalMax ? Minimize2 : Maximize2} label={dock.terminalMax ? 'Restore' : 'Maximize'} onClick={dock.toggleTerminalMax} />
                <IconButton icon={X} label="Close terminal" onClick={dock.closeTerminal} />
              </>
            ),
            view: dock.terminal ? (
              <Suspense>
                <TerminalView request={dock.terminal} visible={dock.terminalActive} onStatus={dock.setTerminalStatus} />
              </Suspense>
            ) : (
              dock.terminalActive && (
                <TerminalPlaceholder canTerminal={dock.canTerminal} connected={connected} onOpen={() => dock.openTerminal(remote?.path ?? null, false)} />
              )
            ),
          }}
        />
      </div>

      <StatusBar connection={conn} syncing={!!syncBase} processing={queue.processing} queue={queue.stats} />

      {dialog === 'sites' && (
        <SiteManager
          initial={sites}
          onClose={() => setDialog(null)}
          onSaved={setSites}
          onError={fail}
          onConnect={(id) => {
            setDialog(null)
            void connect(() => api.connect(id))
          }}
        />
      )}
      {dialog === 'settings' && settings && (
        <SettingsDialog
          initial={settings}
          onClose={() => setDialog(null)}
          onSave={(s) => {
            if (s.showDirectoryComparison !== settings.showDirectoryComparison) setCompare(s.showDirectoryComparison)
            setSettings(s)
            api.saveSettings(s).catch(fail)
            setDialog(null)
          }}
        />
      )}
      {dialog === 'about' && <AboutDialog onClose={() => setDialog(null)} />}
      {promptDialog}
    </div>
  )
}
