import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { platform } from '@tauri-apps/plugin-os'
import { Events, type RemoteSSHApi } from './shared/api'

/** Tauri reports `macos`/`windows`; the renderer uses Node's names. */
const platformName = (): string => {
  const p = platform()
  return p === 'windows' ? 'win32' : p === 'macos' ? 'darwin' : p
}

/** A listener that can be dropped before `listen` has resolved. */
function on<T>(event: string, handle: (payload: T) => void): () => void {
  let off: (() => void) | undefined
  let dropped = false
  void listen<T>(event, (e) => handle(e.payload)).then((fn) => (dropped ? fn() : (off = fn)))
  return () => {
    dropped = true
    off?.()
    off = undefined
  }
}

declare global {
  interface Window {
    remotessh: RemoteSSHApi
  }
}

export const api: RemoteSSHApi = {
  platform: platformName(),
  homeDir: () => invoke('homeDir'),

  getSites: () => invoke('getSites'),
  saveSites: (update) => invoke('saveSites', { update }),
  importSites: () => invoke('importSites'),
  openedSites: () => invoke('openedSites'),
  importOpened: (accept) => invoke('importOpened', { accept }),
  exportSites: () => invoke('exportSites'),
  getSettings: () => invoke('getSettings'),
  saveSettings: (settings) => invoke('saveSettings', { settings }),
  chooseKeyFile: () => invoke('chooseKeyFile'),
  chooseFolder: () => invoke('chooseFolder'),

  connect: (siteID) => invoke('connect', { siteId: siteID }),
  quickConnect: (host, user, password, port) => invoke('quickConnect', { host, user, password, port }),
  reconnect: () => invoke('reconnect'),
  disconnect: () => invoke('disconnect'),

  listRemote: (path) => invoke('listRemote', { path }),
  remoteMkdir: (dir, name) => invoke('remoteMkdir', { dir, name }),
  remoteRename: (dir, from, to) => invoke('remoteRename', { dir, from, to }),
  remoteDelete: (dir, entries) => invoke('remoteDelete', { dir, entries }),
  remoteChmod: (dir, entries) => invoke('remoteChmod', { dir, entries }),
  rawCommand: (command) => invoke('rawCommand', { command }),
  viewEdit: (dir, entry) => invoke('viewEdit', { dir, entry }),

  listLocal: (path) => invoke('listLocal', { path }),
  localMkdir: (dir, name) => invoke('localMkdir', { dir, name }),
  localRename: (dir, from, to) => invoke('localRename', { dir, from, to }),
  localTrash: (dir, names) => invoke('localTrash', { dir, names }),
  localOpen: (dir, names) => invoke('localOpen', { dir, names }),
  localReveal: (dir, names) => invoke('localReveal', { dir, names }),

  download: (entries, remoteDir, localDir) => invoke('download', { entries, remoteDir, localDir }),
  upload: (localPaths, remoteDir) => invoke('upload', { localPaths, remoteDir }),
  queueSnapshot: () => invoke('queueSnapshot'),
  setProcessing: (on) => invoke('setProcessing', { on }),
  stopAll: () => invoke('stopAll'),
  removeTransfers: (ids) => invoke('removeTransfers', { ids }),
  retryTransfers: (ids) => invoke('retryTransfers', { ids }),
  clearFinished: () => invoke('clearFinished'),

  terminalOpen: (cols, rows, dir) => invoke('terminalOpen', { cols, rows, dir }),
  terminalInput: (id, data) => invoke('terminalInput', { id, data }),
  terminalResize: (id, cols, rows) => invoke('terminalResize', { id, cols, rows }),
  terminalClose: (id) => invoke('terminalClose', { id }),
  terminalAck: (id, chars) => invoke('terminalAck', { id, chars }),

  answerPrompt: (id, value) => invoke('answerPrompt', { id, value }),

  onLog: (cb) => on(Events.log, cb),
  onQueue: (cb) => on(Events.queue, cb),
  onPrompt: (cb) => on(Events.prompt, cb),
  onPromptDismiss: (cb) => on(Events.promptDismiss, cb),
  onConnection: (cb) => on(Events.connection, cb),
  onMenu: (cb) => on(Events.menu, cb),
  onSitesChanged: (cb) => on(Events.sites, cb),
  onRefresh: (cb) => on<['local' | 'remote', string]>(Events.refresh, ([pane, dir]) => cb(pane, dir)),
  onTerminal: (cb) => on(Events.terminal, cb),
  onOpened: (cb) => on(Events.opened, cb),
}

window.remotessh = api
