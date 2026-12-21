// scripts/latest-json.mjs: the update manifest of a release, from the packages and their .sig files.
// Fake file names and signatures only.
import { spawnSync } from 'node:child_process'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { describe, expect, it } from 'vitest'

const SCRIPT = join(dirname(fileURLToPath(import.meta.url)), '..', 'scripts', 'latest-json.mjs')

type Manifest = {
  version: string
  notes: string
  pub_date: string
  platforms: Record<string, { signature: string; url: string }>
}
type Script = {
  buildLatestJson(input: {
    files: string[]
    readSig: (name: string) => string
    version: string
    notes?: string
    pubDate: Date
  }): Manifest
  changelogNotes(changelog: string, version: string): string | undefined
  rfc3339(date: Date): string
}
const load = async () => (await import(pathToFileURL(SCRIPT).href)) as Script

const V = '2.1.0'
const PACKAGES = [
  `RemoteSSH_${V}_x64-setup.exe`,
  `RemoteSSH_${V}_arm64-setup.exe`,
  `RemoteSSH_${V}_amd64.AppImage`,
  `RemoteSSH_${V}_aarch64.AppImage`,
  `RemoteSSH_${V}_amd64.deb`,
  `RemoteSSH_${V}_arm64.deb`,
  `RemoteSSH_${V}_universal.app.tar.gz`,
]
const sigOf = (name: string) => `SIG(${name})`
const release = (packages = PACKAGES, extra: string[] = []) => [
  ...packages,
  ...packages.map((p) => `${p}.sig`),
  `RemoteSSH_${V}_universal.dmg`,
  ...extra,
]
const readSig = (name: string) => `${sigOf(name.replace(/\.sig$/, ''))}\n`
const DATE = new Date('2026-12-17T09:08:07.654Z')
const BASE = `https://github.com/Fahed-Alhammadi/RemoteSSH/releases/download/v${V}/`

describe('latest-json', () => {
  it('maps every package to its platform keys, with the signature and release URL', async () => {
    const { buildLatestJson } = await load()
    const m = buildLatestJson({ files: release(), readSig, version: V, notes: 'Notes.', pubDate: DATE })
    expect(m.version).toBe(V)
    expect(m.notes).toBe('Notes.')
    expect(m.pub_date).toBe('2026-12-17T09:08:07Z')
    const expected: Record<string, string> = {
      'windows-x86_64': `RemoteSSH_${V}_x64-setup.exe`,
      'windows-x86_64-nsis': `RemoteSSH_${V}_x64-setup.exe`,
      'windows-aarch64': `RemoteSSH_${V}_arm64-setup.exe`,
      'windows-aarch64-nsis': `RemoteSSH_${V}_arm64-setup.exe`,
      'linux-x86_64': `RemoteSSH_${V}_amd64.AppImage`,
      'linux-x86_64-appimage': `RemoteSSH_${V}_amd64.AppImage`,
      'linux-aarch64': `RemoteSSH_${V}_aarch64.AppImage`,
      'linux-aarch64-appimage': `RemoteSSH_${V}_aarch64.AppImage`,
      'linux-x86_64-deb': `RemoteSSH_${V}_amd64.deb`,
      'linux-aarch64-deb': `RemoteSSH_${V}_arm64.deb`,
      'darwin-aarch64': `RemoteSSH_${V}_universal.app.tar.gz`,
      'darwin-x86_64': `RemoteSSH_${V}_universal.app.tar.gz`,
      'darwin-aarch64-app': `RemoteSSH_${V}_universal.app.tar.gz`,
      'darwin-x86_64-app': `RemoteSSH_${V}_universal.app.tar.gz`,
    }
    expect(Object.keys(m.platforms).sort()).toEqual(Object.keys(expected).sort())
    for (const [key, file] of Object.entries(expected)) {
      expect(m.platforms[key]).toEqual({ signature: sigOf(file), url: BASE + file })
    }
  })

  it('points the plain Linux keys at the AppImage, never the .deb', async () => {
    const { buildLatestJson } = await load()
    const m = buildLatestJson({ files: release(), readSig, version: V, pubDate: DATE })
    expect(m.platforms['linux-x86_64'].url).toMatch(/\.AppImage$/)
    expect(m.platforms['linux-aarch64'].url).toMatch(/\.AppImage$/)
    expect(m.platforms['linux-x86_64-deb'].url).toMatch(/\.deb$/)
  })

  it('links the release notes when the changelog has no section', async () => {
    const { buildLatestJson } = await load()
    const m = buildLatestJson({ files: release(), readSig, version: V, pubDate: DATE })
    expect(m.notes).toContain(`/releases/tag/v${V}`)
  })

  it('refuses a missing package, a missing signature, an empty signature and duplicates', async () => {
    const { buildLatestJson } = await load()
    const build = (files: string[], sig = readSig) => () =>
      buildLatestJson({ files, readSig: sig, version: V, pubDate: DATE })
    expect(build(release(PACKAGES.slice(1)))).toThrow(/windows-x86_64: expected one file/)
    expect(build(release(PACKAGES.filter((p) => !p.endsWith('.app.tar.gz'))))).toThrow(/darwin-aarch64: expected one file/)
    expect(build(release().filter((f) => f !== `RemoteSSH_${V}_arm64.deb.sig`))).toThrow(/arm64\.deb: no updater signature/)
    expect(build(release(), () => ' \n')).toThrow(/\.sig is empty/)
    expect(build(release(PACKAGES, [`RemoteSSH_${V}_x86_64.AppImage`]))).toThrow(/linux-x86_64: expected one file/)
  })

  it('ignores packages of another version and refuses a version that is not X.Y.Z', async () => {
    const { buildLatestJson } = await load()
    const old = PACKAGES.map((p) => p.replace(V, '2.0.0'))
    expect(() => buildLatestJson({ files: release(old), readSig, version: V, pubDate: DATE })).toThrow(/found none/)
    expect(() => buildLatestJson({ files: release(), readSig, version: 'v2.1.0', pubDate: DATE })).toThrow(/Not a release version/)
  })

  it('reads the version section of the changelog', async () => {
    const { changelogNotes } = await load()
    const changelog = '# Changelog\n\n## Unreleased\n\n- Next.\n\n## 2.1.0 (2026-12-20)\n\n**Big.**\n\n- One.\n\n## 2.0.0 (2026-12-18)\n\n- Old.\n'
    expect(changelogNotes(changelog, '2.1.0')).toBe('**Big.**\n\n- One.')
    expect(changelogNotes(changelog, '2.0.0')).toBe('- Old.')
    expect(changelogNotes(changelog, '2.0')).toBeUndefined()
    expect(changelogNotes(changelog, '3.0.0')).toBeUndefined()
  })

  it('CLI writes the file, and writes nothing when a package is missing', () => {
    const dir = mkdtempSync(join(tmpdir(), 'latest-json-'))
    try {
      const assets = join(dir, 'assets')
      mkdirSync(assets)
      for (const p of PACKAGES) {
        writeFileSync(join(assets, p), 'x')
        writeFileSync(join(assets, `${p}.sig`), `${sigOf(p)}\n`)
      }
      writeFileSync(join(dir, 'CHANGELOG.md'), `## ${V} (2026-12-20)\n\n**Big.**\n`)
      const out = join(dir, 'latest.json')
      const ok = spawnSync(process.execPath, [SCRIPT, '--dir', assets, '--version', V, '--changelog', join(dir, 'CHANGELOG.md'), '--out', out], { encoding: 'utf8' })
      expect(ok.status).toBe(0)
      const m = JSON.parse(readFileSync(out, 'utf8')) as Manifest
      expect(m.notes).toBe('**Big.**')
      expect(Object.keys(m.platforms)).toHaveLength(14)
      expect(m.pub_date).toMatch(/^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$/)

      rmSync(out)
      rmSync(join(assets, `RemoteSSH_${V}_x64-setup.exe.sig`))
      const bad = spawnSync(process.execPath, [SCRIPT, '--dir', assets, '--version', V, '--out', out], { encoding: 'utf8' })
      expect(bad.status).toBe(1)
      expect(bad.stderr).toMatch(/::error::latest\.json not written/)
      expect(existsSync(out)).toBe(false)

      const usage = spawnSync(process.execPath, [SCRIPT, '--dir', assets], { encoding: 'utf8' })
      expect(usage.status).toBe(2)
    } finally {
      rmSync(dir, { recursive: true, force: true })
    }
  })
})
