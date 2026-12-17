// Collects the licenses of the third-party code that ships inside the app, for About > Third-party licenses.
// npm: runtime dependencies are followed through node_modules; the renderer's bundled libraries are listed by
// name. Rust: `cargo about generate` (src-tauri/about.toml) lists every crate built into the app; it fails when
// a crate has no accepted license, and so does the build.
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'

const bundled = ['react', 'react-dom', 'scheduler', 'lucide-react', '@xterm/xterm', '@xterm/addon-fit']

/** @returns {{ name: string, version: string, license: string, text: string }[]} sorted by name */
export function collectNotices(root = process.cwd()) {
  const pkg = JSON.parse(readFileSync(join(root, 'package.json'), 'utf8'))
  const seen = new Map()
  const visit = (name, follow = true) => {
    if (seen.has(name)) return
    const dir = join(root, 'node_modules', name)
    if (!existsSync(join(dir, 'package.json'))) return
    const meta = JSON.parse(readFileSync(join(dir, 'package.json'), 'utf8'))
    const file = readdirSync(dir).find((f) => /^(licen[cs]e|copying)(\.|$)/i.test(f))
    const license = typeof meta.license === 'string' ? meta.license : (meta.licenses?.[0]?.type ?? '')
    if (!file && !license) throw new Error(`No license found for ${name}`)
    // A few packages declare their license in package.json only; name it and its author.
    const author = typeof meta.author === 'string' ? meta.author : meta.author?.name
    const text = file
      ? readFileSync(join(dir, file), 'utf8').trim()
      : `Licensed under the ${license} license${author ? `, copyright ${author}` : ''}. The package ships no license file.`
    seen.set(name, { name, version: meta.version, license: license || 'See text', text })
    if (follow) for (const dep of Object.keys(meta.dependencies ?? {})) visit(dep)
  }
  for (const name of Object.keys(pkg.dependencies ?? {})) visit(name)
  for (const name of bundled) visit(name, false)
  return [...seen.values()].sort((a, b) => a.name.localeCompare(b.name))
}

/**
 * The Rust crates' licenses, one entry per distinct license text with the crates under it.
 * Cached in src-tauri/target/notices/ until Cargo.lock, Cargo.toml or about.toml change.
 * @returns {{ license: string, text: string, crates: { name: string, version: string }[] }[]}
 */
export function collectCrateNotices(root = process.cwd()) {
  const crate = join(root, 'src-tauri')
  const manifest = join(crate, 'Cargo.toml')
  const key = createHash('sha256')
  for (const f of ['Cargo.lock', 'Cargo.toml', 'about.toml']) key.update(readFileSync(join(crate, f)))
  const cacheDir = join(crate, 'target', 'notices')
  const cache = join(cacheDir, `crates-${key.digest('hex').slice(0, 16)}.json`)
  if (existsSync(cache)) return JSON.parse(readFileSync(cache, 'utf8'))

  const run = (args) => {
    try {
      return execFileSync('cargo', args, { cwd: crate, encoding: 'utf8', maxBuffer: 256 * 1024 * 1024, stdio: ['ignore', 'pipe', 'pipe'] })
    } catch (e) {
      const missing = /no such command: `about`/.test(String(e.stderr))
      throw new Error(
        missing
          ? 'cargo-about is not installed: cargo install --locked cargo-about --features cli'
          : `cargo ${args[0]} failed (a crate without an accepted license fails here, see src-tauri/about.toml):\n${e.stderr}`,
      )
    }
  }
  // Fetch first, then read only local files: no license lookups over the network.
  run(['fetch', '--locked', '--manifest-path', manifest])
  const about = JSON.parse(run(['about', 'generate', '--format', 'json', '--frozen', '--manifest-path', manifest]))

  const own = new Set(['remotessh'])
  const notices = []
  for (const l of about.licenses) {
    const crates = l.used_by
      .map((u) => ({ name: u.crate.name, version: u.crate.version }))
      .filter((c) => !own.has(c.name))
      .sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version))
    if (crates.length) notices.push({ license: l.id, text: l.text.trim(), crates })
  }
  notices.sort((a, b) => a.crates[0].name.localeCompare(b.crates[0].name) || a.license.localeCompare(b.license))
  mkdirSync(cacheDir, { recursive: true })
  writeFileSync(cache, JSON.stringify(notices))
  return notices
}
