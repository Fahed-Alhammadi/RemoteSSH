import react from '@vitejs/plugin-react'
import { defineConfig, type Plugin } from 'vite'
// @ts-expect-error plain JS build script without type declarations
import { collectNotices } from './scripts/notices.mjs'

/** `virtual:licenses`: the app's own LICENSE and the third-party notices, bundled so About works offline. */
function licenses(): Plugin {
  const id = 'virtual:licenses'
  return {
    name: 'remotessh-licenses',
    resolveId: (source) => (source === id ? '\0' + id : undefined),
    async load(source) {
      if (source !== '\0' + id) return
      const { readFileSync } = await import('node:fs')
      const license = readFileSync(new URL('../LICENSE', import.meta.url), 'utf8').trim()
      return `export const license = ${JSON.stringify(license)}\nexport const notices = ${JSON.stringify(collectNotices())}\n`
    },
  }
}

export default defineConfig({
  root: 'src/renderer',
  base: './',
  plugins: [react(), licenses()],
  build: {
    outDir: '../../out/renderer',
    emptyOutDir: true,
    target: 'chrome140',
  },
})
