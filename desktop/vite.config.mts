import react from '@vitejs/plugin-react'
import { defineConfig, type Plugin } from 'vite'

/** `virtual:licenses`: empty for now; the real LICENSE and notices come with the About page work (Task 11). */
function licenses(): Plugin {
  const id = 'virtual:licenses'
  return {
    name: 'remotessh-licenses',
    resolveId: (source) => (source === id ? '\0' + id : undefined),
    load: (source) => (source === '\0' + id ? 'export const license = ""\nexport const notices = []\n' : undefined),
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
