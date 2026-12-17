import react from '@vitejs/plugin-react'
import { join, resolve } from 'node:path'
import { defineConfig, type Plugin } from 'vite'
// @ts-expect-error plain JS build script without type declarations
import { collectCrateNotices, collectNotices } from './scripts/notices.mjs'

/**
 * `virtual:licenses`: the app's own LICENSE and the third-party notices (npm packages and Rust crates), bundled so
 * About works offline. The build fails when a package or crate has no acceptable license (scripts/notices.mjs).
 */
function licenses(): Plugin {
  const id = 'virtual:licenses'
  return {
    name: 'remotessh-licenses',
    resolveId: (source) => (source === id ? '\0' + id : undefined),
    async load(source) {
      if (source !== '\0' + id) return
      const { readFileSync } = await import('node:fs')
      const license = readFileSync(new URL('../LICENSE', import.meta.url), 'utf8').trim()
      return [
        `export const license = ${JSON.stringify(license)}`,
        `export const notices = ${JSON.stringify(collectNotices())}`,
        `export const crateNotices = ${JSON.stringify(collectCrateNotices())}`,
        '',
      ].join('\n')
    },
  }
}

/**
 * Fails the build when the bundle refers to a file next to index.html (`./icon.png`) that is not in the output:
 * such files come from `publicDir`, and a missing one is only seen as a broken image in the packaged app.
 */
function checkRelativeAssets(): Plugin {
  let outDir = ''
  return {
    name: 'remotessh-check-assets',
    apply: 'build',
    configResolved(config) {
      outDir = resolve(config.root, config.build.outDir)
    },
    async closeBundle() {
      const { existsSync, readdirSync, readFileSync } = await import('node:fs')
      const assets = join(outDir, 'assets')
      // closeBundle also runs after a failed build: let that build's own error be the one reported.
      if (!existsSync(assets)) return
      const missing = new Set<string>()
      for (const file of readdirSync(assets).filter((f) => f.endsWith('.js'))) {
        for (const m of readFileSync(join(assets, file), 'utf8').matchAll(/["'`]\.\/([\w.-]+\.(?:png|svg|ico|webp))["'`]/g)) {
          if (!existsSync(join(outDir, m[1]))) missing.add(m[1])
        }
      }
      if (missing.size) throw new Error(`The app refers to files that are not in ${outDir}: ${[...missing].join(', ')}`)
    },
  }
}

// WebKit (WebKitGTK on Linux, WKWebView on macOS) still needs prefixes such as -webkit-user-select, which the
// minifier drops for a Chromium-only target; WebView2 (Windows) is Chromium.
const targets = ['chrome105', 'safari15']

export default defineConfig({
  base: './',
  // assets/icon.png (the shared app icon, unchanged) is served as ./icon.png: sidebar and About.
  publicDir: '../assets',
  plugins: [react(), licenses(), checkRelativeAssets()],
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    target: targets,
    cssTarget: targets,
  },
})
