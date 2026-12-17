// The production build (vite.config.mts) into a temporary folder: files the page loads by relative path are
// shipped, and the CSS keeps what WebKitGTK (Linux) and WKWebView need, which a Chromium-only minify drops.
import { mkdtempSync, readFileSync, readdirSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { build } from 'vite'
import { afterAll, beforeAll, describe, expect, it } from 'vitest'

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..')
let out = ''
let css = ''
let js = ''

beforeAll(async () => {
  out = mkdtempSync(join(tmpdir(), 'remotessh-build-'))
  await build({ root: ROOT, configFile: join(ROOT, 'vite.config.mts'), mode: 'production', logLevel: 'silent', build: { outDir: out } })
  const assets = join(out, 'assets')
  const read = (ext: string) =>
    readdirSync(assets)
      .filter((f) => f.endsWith(ext))
      .map((f) => readFileSync(join(assets, f), 'utf8'))
      .join('\n')
  css = read('.css')
  js = read('.js')
  // A cold runner also fetches crates and runs cargo-about for the license notices (several minutes on Windows).
}, 600_000)

afterAll(() => {
  if (out) rmSync(out, { recursive: true, force: true })
})

describe('production build', () => {
  it('ships the app icon unchanged as ./icon.png', () => {
    expect(/["'`]\.\/icon\.png["'`]/.test(js)).toBe(true)
    expect(readFileSync(join(out, 'icon.png')).equals(readFileSync(join(ROOT, '..', 'assets', 'icon.png')))).toBe(true)
  })

  it('keeps the WebKit prefixes', () => {
    expect(css).toMatch(/body\{[^}]*-webkit-user-select:none/)
    expect(css).toMatch(/html\.dragging \*\{[^}]*-webkit-user-select:none!important/)
    expect(css).toContain('-webkit-backdrop-filter:')
  })

  it('keeps the fallbacks for older webviews and both colour schemes', () => {
    expect(css).toContain('@supports not (transition-timing-function:linear(0, 1))')
    expect(css).toMatch(/--spring:linear\(/)
    expect(css).toMatch(/@supports not \(\(-webkit-backdrop-filter:blur\(1px\)\) or \(backdrop-filter:blur\(1px\)\)\)/)
    expect(css).toContain('prefers-color-scheme:dark')
    expect(css).toContain('prefers-reduced-transparency:reduce')
  })
})
