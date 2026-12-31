import type {
  AppSettings,
  ConnectionInfo,
  FileEntry,
  LocalListing,
  LogLine,
  MenuAction,
  OpenedSites,
  PromptEnvelope,
  RemoteListing,
  SitesState,
  SitesUpdate,
  TransferItem,
} from './types'

export interface ConnectResult {
  connection: ConnectionInfo
  remote: RemoteListing | null
  /** Site's default local directory, when set and present. */
  localPath: string | null
}

/** Terminal output; `ended` is set once, when the shell has exited ("exit 1", "closed"). */
export interface TerminalEvent {
  id: number
  data: string
  ended?: string
}

export interface QueueUpdate {
  upserts: TransferItem[]
  removed: string[]
  processing: boolean
}

/** The API the preload script exposes to the renderer as `window.remotessh`. */
export interface RemoteSSHApi {
  platform: string
  homeDir(): Promise<string>

  // Sites and settings
  getSites(): Promise<SitesState>
  saveSites(update: SitesUpdate): Promise<SitesState>
  importSites(): Promise<SitesState | null>
  /** The next site list opened from the desktop (double click), waiting for an answer. */
  openedSites(): Promise<OpenedSites | null>
  /** Answers for the file `openedSites` named: imports it or drops it. */
  importOpened(accept: boolean): Promise<SitesState | null>
  exportSites(): Promise<void>
  getSettings(): Promise<AppSettings>
  saveSettings(settings: AppSettings): Promise<void>
  chooseKeyFile(): Promise<string | null>
  chooseFolder(): Promise<string | null>

  // Connection
  connect(siteID: string): Promise<ConnectResult>
  quickConnect(host: string, user: string, password: string, port: string): Promise<ConnectResult>
  reconnect(): Promise<ConnectResult>
  disconnect(): Promise<void>

  // Remote
  listRemote(path: string): Promise<RemoteListing>
  remoteMkdir(dir: string, name: string): Promise<void>
  remoteRename(dir: string, from: string, to: string): Promise<void>
  remoteDelete(dir: string, entries: FileEntry[]): Promise<void>
  remoteChmod(dir: string, entries: FileEntry[]): Promise<void>
  rawCommand(command: string): Promise<string>
  viewEdit(dir: string, entry: FileEntry): Promise<void>

  // Local
  listLocal(path: string): Promise<LocalListing>
  localMkdir(dir: string, name: string): Promise<void>
  localRename(dir: string, from: string, to: string): Promise<void>
  localTrash(dir: string, names: string[]): Promise<void>
  localOpen(dir: string, names: string[]): Promise<void>
  localReveal(dir: string, names: string[]): Promise<void>

  // Transfers
  download(entries: FileEntry[], remoteDir: string, localDir: string): Promise<void>
  upload(localPaths: string[], remoteDir: string): Promise<void>
  queueSnapshot(): Promise<QueueUpdate>
  setProcessing(on: boolean): Promise<void>
  stopAll(): Promise<void>
  removeTransfers(ids: string[]): Promise<void>
  retryTransfers(ids: string[]): Promise<void>
  clearFinished(): Promise<void>

  // Terminal (SSH shell on its own connection to the current site)
  terminalOpen(cols: number, rows: number, dir: string | null): Promise<number>
  terminalInput(id: number, data: string): Promise<void>
  terminalResize(id: number, cols: number, rows: number): Promise<void>
  terminalClose(id: number): Promise<void>
  /** Flow control: `chars` of terminal output have been drawn. */
  terminalAck(id: number, chars: number): Promise<void>

  // Prompts
  answerPrompt(id: number, value: unknown): Promise<void>

  // Events (each returns an unsubscribe function)
  onLog(cb: (lines: LogLine[]) => void): () => void
  onQueue(cb: (update: QueueUpdate) => void): () => void
  onPrompt(cb: (prompt: PromptEnvelope) => void): () => void
  /** The question `id` no longer matters (its connect was cancelled). */
  onPromptDismiss(cb: (id: number) => void): () => void
  onConnection(cb: (info: ConnectionInfo) => void): () => void
  onMenu(cb: (action: MenuAction) => void): () => void
  onSitesChanged(cb: (state: SitesState) => void): () => void
  onRefresh(cb: (pane: 'local' | 'remote', dir: string) => void): () => void
  onTerminal(cb: (events: TerminalEvent[]) => void): () => void
  /** A site list was opened from the desktop: ask `openedSites`. */
  onOpened(cb: () => void): () => void
}

/** IPC channel names; invoke channels mirror the API method names. */
export const Events = {
  log: 'event:log',
  queue: 'event:queue',
  prompt: 'event:prompt',
  promptDismiss: 'event:prompt-dismiss',
  connection: 'event:connection',
  menu: 'event:menu',
  sites: 'event:sites',
  refresh: 'event:refresh',
  terminal: 'event:terminal',
  opened: 'event:opened',
} as const

export const invokeMethods = [
  'homeDir', 'getSites', 'saveSites', 'importSites', 'openedSites', 'importOpened', 'exportSites', 'getSettings', 'saveSettings',
  'chooseKeyFile', 'chooseFolder', 'connect', 'quickConnect', 'reconnect', 'disconnect',
  'listRemote', 'remoteMkdir', 'remoteRename', 'remoteDelete', 'remoteChmod', 'rawCommand', 'viewEdit',
  'listLocal', 'localMkdir', 'localRename', 'localTrash', 'localOpen', 'localReveal',
  'download', 'upload', 'queueSnapshot', 'setProcessing', 'stopAll', 'removeTransfers', 'retryTransfers',
  'clearFinished', 'terminalOpen', 'terminalInput', 'terminalResize', 'terminalClose', 'terminalAck', 'answerPrompt',
] as const satisfies readonly (keyof RemoteSSHApi)[]

export type InvokeMethod = (typeof invokeMethods)[number]
