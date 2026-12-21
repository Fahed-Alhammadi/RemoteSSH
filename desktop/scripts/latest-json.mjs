#!/usr/bin/env node
// Writes latest.json, the update manifest the app reads on macOS, Windows and Linux, from
// https://github.com/Fahed-Alhammadi/RemoteSSH/releases/latest/download/latest.json (tauri-plugin-updater).
//   node desktop/scripts/latest-json.mjs --dir DIR --version X.Y.Z [--changelog CHANGELOG.md] --out FILE
// DIR holds the release's installers with their updater signatures (FILE.sig, written by `tauri build`
// with createUpdaterArtifacts). Every platform must be there, each exactly once, with its signature,
// or nothing is written and the script exits 1, so a release never announces a missing package.
//
// The plugin looks up `{os}-{arch}-{installer}` first, then `{os}-{arch}`. The installer-specific keys
// matter on Linux: a .deb install must download the .deb (an AppImage would fail to install). The
// plain keys point at NSIS (Windows) and the AppImage (Linux). macOS has one universal build
// (Apple silicon and Intel): its .app.tar.gz serves both architectures. The .dmg is for download only.
import { readdirSync, readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'

export const BASE_URL = 'https://github.com/Fahed-Alhammadi/RemoteSSH/releases/download'

const esc = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')

/** The packages of version `v`, as Tauri names them, and the manifest keys each one serves. */
function packages(v) {
  const p = `RemoteSSH_${esc(v)}_`
  return [
    { pattern: new RegExp(`^${p}x64-setup\\.exe$`), keys: ['windows-x86_64', 'windows-x86_64-nsis'] },
    { pattern: new RegExp(`^${p}arm64-setup\\.exe$`), keys: ['windows-aarch64', 'windows-aarch64-nsis'] },
    { pattern: new RegExp(`^${p}(amd64|x86_64)\\.AppImage$`), keys: ['linux-x86_64', 'linux-x86_64-appimage'] },
    { pattern: new RegExp(`^${p}(aarch64|arm64)\\.AppImage$`), keys: ['linux-aarch64', 'linux-aarch64-appimage'] },
    { pattern: new RegExp(`^${p}(amd64|x86_64)\\.deb$`), keys: ['linux-x86_64-deb'] },
    { pattern: new RegExp(`^${p}(arm64|aarch64)\\.deb$`), keys: ['linux-aarch64-deb'] },
    {
      pattern: new RegExp(`^${p}universal\\.app\\.tar\\.gz$`),
      keys: ['darwin-aarch64', 'darwin-x86_64', 'darwin-aarch64-app', 'darwin-x86_64-app'],
    },
  ]
}

/** The section of CHANGELOG.md for `version` (`## X.Y.Z (date)` up to the next `## `), trimmed, or undefined. */
export function changelogNotes(changelog, version) {
  const lines = changelog.split(/\r?\n/)
  const start = lines.findIndex((l) => new RegExp(`^## ${esc(version)}(\\s|$)`).test(l))
  if (start < 0) return undefined
  const rest = lines.slice(start + 1)
  const end = rest.findIndex((l) => /^## /.test(l))
  const text = (end < 0 ? rest : rest.slice(0, end)).join('\n').trim()
  return text || undefined
}

/** RFC 3339 in UTC, without fractional seconds. */
export const rfc3339 = (date) => date.toISOString().replace(/\.\d{3}Z$/, 'Z')

/**
 * @param {{ files: string[], readSig: (name: string) => string, version: string, notes?: string, pubDate: Date }} input
 * `files` are the names in the release folder; `readSig` returns the content of a `.sig` file.
 */
export function buildLatestJson({ files, readSig, version, notes, pubDate }) {
  if (!/^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$/.test(version)) throw new Error(`Not a release version: ${version}`)
  const platforms = {}
  const problems = []
  for (const { pattern, keys } of packages(version)) {
    const found = files.filter((f) => pattern.test(f))
    if (found.length !== 1) {
      problems.push(`${keys[0]}: expected one file matching ${pattern}, found ${found.length ? found.join(', ') : 'none'}`)
      continue
    }
    const name = found[0]
    if (!files.includes(`${name}.sig`)) {
      problems.push(`${name}: no updater signature (${name}.sig)`)
      continue
    }
    const signature = readSig(`${name}.sig`).trim()
    if (!signature) {
      problems.push(`${name}.sig is empty`)
      continue
    }
    const url = `${BASE_URL}/v${version}/${encodeURIComponent(name)}`
    for (const key of keys) platforms[key] = { signature, url }
  }
  if (problems.length) throw new Error(`latest.json not written:\n  ${problems.join('\n  ')}`)
  return {
    version,
    notes: notes ?? `See the release notes: https://github.com/Fahed-Alhammadi/RemoteSSH/releases/tag/v${version}`,
    pub_date: rfc3339(pubDate),
    platforms,
  }
}

function main() {
  const args = process.argv.slice(2)
  const opt = {}
  for (let i = 0; i < args.length; i += 2) {
    const [name, value] = [args[i], args[i + 1]]
    if (!['--dir', '--version', '--changelog', '--out'].includes(name) || value === undefined) {
      console.error('usage: latest-json.mjs --dir DIR --version X.Y.Z [--changelog CHANGELOG.md] --out FILE')
      process.exit(2)
    }
    opt[name.slice(2)] = value
  }
  if (!opt.dir || !opt.version || !opt.out) {
    console.error('usage: latest-json.mjs --dir DIR --version X.Y.Z [--changelog CHANGELOG.md] --out FILE')
    process.exit(2)
  }
  const notes = opt.changelog ? changelogNotes(readFileSync(opt.changelog, 'utf8'), opt.version) : undefined
  try {
    const manifest = buildLatestJson({
      files: readdirSync(opt.dir),
      readSig: (name) => readFileSync(join(opt.dir, name), 'utf8'),
      version: opt.version,
      notes,
      pubDate: new Date(),
    })
    writeFileSync(opt.out, `${JSON.stringify(manifest, null, 2)}\n`)
    console.log(`Wrote ${opt.out}: ${Object.keys(manifest.platforms).join(', ')}`)
  } catch (e) {
    console.error(`::error::${String(e.message).split('\n')[0]}`)
    console.error(e.message)
    process.exit(1)
  }
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) main()
