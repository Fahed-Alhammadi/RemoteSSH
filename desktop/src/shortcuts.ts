import type { MenuAction } from './shared/types'

/** The parts of a keyboard event a menu shortcut depends on. */
export interface ShortcutKey {
  code: string
  ctrlKey: boolean
  shiftKey: boolean
  altKey: boolean
  metaKey: boolean
  defaultPrevented: boolean
}

/** Ctrl+<code> (and Ctrl+Shift+<code>) shortcuts of the Windows/Linux menu, as in Electron's `main.ts`. */
const ctrl: Record<string, MenuAction> = {
  KeyS: 'siteManager',
  Comma: 'settings',
  KeyR: 'reconnect',
  KeyD: 'disconnect',
  KeyP: 'toggleQueue',
  Period: 'stopAll',
}
const ctrlShift: Record<string, MenuAction> = {
  KeyI: 'importSites',
  KeyE: 'exportSites',
  KeyH: 'toggleHidden',
  KeyC: 'toggleCompare',
  KeyY: 'toggleSync',
  KeyL: 'toggleLog',
}

/**
 * The menu action for a key, or null. A native menu accelerator would take the key before the page
 * sees it, so on Windows and Linux the page handles the menu shortcuts itself, after the terminal had
 * its chance: a key the terminal used (Ctrl+D, Ctrl+R, Ctrl+Shift+C copy...) is `defaultPrevented`
 * and stays there. Ctrl+` always toggles the terminal (the terminal leaves it alone). On macOS the
 * native menu has the accelerators (Cmd), so only Ctrl+` is handled here.
 */
export function menuShortcut(e: ShortcutKey, platform: string): MenuAction | null {
  if (e.metaKey || e.altKey) return null
  if (e.ctrlKey && !e.shiftKey && e.code === 'Backquote') return 'toggleTerminal'
  if (platform === 'darwin' || e.defaultPrevented) return null
  if (!e.ctrlKey) return !e.shiftKey && e.code === 'F5' ? 'refresh' : null
  return (e.shiftKey ? ctrlShift : ctrl)[e.code] ?? null
}
