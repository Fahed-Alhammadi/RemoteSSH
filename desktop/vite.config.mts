import react from '@vitejs/plugin-react'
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

export default defineConfig({
  base: './',
  plugins: [react(), licenses()],
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    target: 'chrome105',
  },
})
