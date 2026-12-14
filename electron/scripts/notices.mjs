// Collects the licenses of the third-party code that ships inside the app, for About > Third-party licenses.
// Runtime dependencies are followed through node_modules; the renderer's bundled libraries and Electron itself are
// listed by name. Optional native add-ons that the packages exclude (electron-builder.json) are left out.
import { existsSync, readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'

const bundled = ['react', 'react-dom', 'scheduler', 'lucide-react', '@xterm/xterm', '@xterm/addon-fit', 'electron']
const excluded = new Set(['cpu-features', 'buildcheck', 'nan'])

/** @returns {{ name: string, version: string, license: string, text: string }[]} sorted by name */
export function collectNotices(root = process.cwd()) {
  const pkg = JSON.parse(readFileSync(join(root, 'package.json'), 'utf8'))
  const seen = new Map()
  const visit = (name, follow = true) => {
    if (seen.has(name) || excluded.has(name)) return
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
  // Bundled libraries' own dependencies are listed explicitly (Electron's npm package only has install-time ones).
  for (const name of bundled) visit(name, false)
  return [...seen.values()].sort((a, b) => a.name.localeCompare(b.name))
}
