import fs from 'node:fs'
import path from 'node:path'
import { app, dialog, net, shell, type BrowserWindow, type MessageBoxOptions } from 'electron'
import { autoUpdater } from 'electron-updater'
import { compareVersions, errorMessage, versionFromLatestYml } from '../shared/util'
import { verifyUpdate } from './updateSignature'

/** Releases come from this GitHub repository (also set as `publish` in electron-builder.json). */
const REPO = 'Fahed-Alhammadi/RemoteSSH'

/**
 * Updates from GitHub releases. The Windows installer, AppImage and .deb builds download the new version
 * in the background (the startup check asks nothing; "Check for Updates…" asks first): electron-updater
 * checks its SHA-512, then the download must be listed in the release's signed update-signatures.json
 * (updateSignature.ts). Only then does the app say the update is ready: restart now, or it is installed
 * when the app quits. The portable .exe and .tar.gz builds can only point to the download page.
 * Nothing here uses the GitHub API (60 requests an hour per address): the checks are plain downloads.
 */
export class Updater {
  private busy = false
  /** The version that is downloaded, verified and waiting for a restart. */
  private ready: string | null = null

  constructor(private readonly window: () => BrowserWindow | null) {}

  /** `manual` checks report "up to date" and errors; startup checks stay silent unless there is an update. */
  async check(manual: boolean): Promise<void> {
    if (this.busy) return
    this.busy = true
    try {
      if (this.canInstall) await this.checkAndInstall(manual)
      else await this.checkOnly(manual)
    } catch (e) {
      if (manual) await this.box({ type: 'error', message: 'Could not check for updates', detail: errorMessage(e) })
    } finally {
      this.busy = false
    }
  }

  private get canInstall(): boolean {
    if (!app.isPackaged) return false
    if (process.platform === 'win32') return !process.env.PORTABLE_EXECUTABLE_DIR
    if (process.platform === 'linux') return !!process.env.APPIMAGE || packageType() === 'deb'
    return false
  }

  private async checkAndInstall(manual: boolean): Promise<void> {
    if (this.ready) return this.offerRestart(this.ready)
    autoUpdater.autoDownload = false
    // Installed on quit only once the download passed verifyUpdate() below.
    autoUpdater.autoInstallOnAppQuit = false
    const result = await autoUpdater.checkForUpdates()
    if (!result?.isUpdateAvailable) return this.upToDate(manual)
    const version = result.updateInfo.version
    if (manual) {
      const choice = await this.box({
        message: `RemoteSSH ${version} is available`,
        detail: `You have version ${app.getVersion()}. Download and install it now?`,
        buttons: ['Download', 'Later'],
        defaultId: 0,
        cancelId: 1,
      })
      if (choice !== 0) return
    }

    const onProgress = (p: { percent: number }) => this.window()?.setProgressBar(p.percent / 100)
    autoUpdater.on('download-progress', onProgress)
    let files: string[]
    try {
      files = await autoUpdater.downloadUpdate()
    } finally {
      autoUpdater.off('download-progress', onProgress)
      this.window()?.setProgressBar(-1)
    }
    try {
      await verifyUpdate(`https://github.com/${REPO}/releases/download/v${version}`, version, files, (url) => net.fetch(url))
    } catch (e) {
      for (const f of files) fs.rmSync(f, { force: true })
      // A background download that fails its check stays quiet; the next start tries again.
      if (manual) await this.box({ type: 'error', message: 'The update was not installed', detail: errorMessage(e) })
      return
    }
    autoUpdater.autoInstallOnAppQuit = true
    this.ready = version
    await this.offerRestart(version)
  }

  private async offerRestart(version: string): Promise<void> {
    const restart = await this.box({
      message: `RemoteSSH ${version} is ready to install`,
      detail: 'Restart now to finish updating, or it will be installed when you quit.',
      buttons: ['Restart Now', 'Later'],
      defaultId: 0,
      cancelId: 1,
    })
    if (restart === 0) autoUpdater.quitAndInstall()
  }

  private async checkOnly(manual: boolean): Promise<void> {
    // latest.yml of the newest release: every release has it (electron-builder writes it for the Windows build).
    const res = await net.fetch(`https://github.com/${REPO}/releases/latest/download/latest.yml`, { cache: 'no-store' })
    if (res.status === 404) return this.upToDate(manual) // no published release yet
    if (!res.ok) throw new Error(`GitHub returned HTTP ${res.status}.`)
    const version = versionFromLatestYml(await res.text())
    if (!version) throw new Error('The release has no readable latest.yml.')
    if (compareVersions(version, app.getVersion()) <= 0) return this.upToDate(manual)
    const choice = await this.box({
      message: `RemoteSSH ${version} is available`,
      detail: `You have version ${app.getVersion()}. This build can't update itself; download the new version from GitHub.`,
      buttons: ['Open Download Page', 'Later'],
      defaultId: 0,
      cancelId: 1,
    })
    if (choice === 0) await shell.openExternal(`https://github.com/${REPO}/releases/tag/v${version}`)
  }

  private async upToDate(manual: boolean): Promise<void> {
    if (manual) await this.box({ message: "You're up to date", detail: `RemoteSSH ${app.getVersion()} is the latest version.` })
  }

  private async box(options: MessageBoxOptions): Promise<number> {
    const win = this.window()
    const opts = { type: 'info' as const, title: 'Software Update', ...options }
    return (win ? await dialog.showMessageBox(win, opts) : await dialog.showMessageBox(opts)).response
  }
}

/** electron-builder writes `package-type` into resources for .deb/.rpm builds. */
function packageType(): string | null {
  try {
    return fs.readFileSync(path.join(process.resourcesPath, 'package-type'), 'utf8').trim()
  } catch {
    return null
  }
}
