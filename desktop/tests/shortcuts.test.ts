import { describe, expect, it } from 'vitest'
import { menuShortcut, type ShortcutKey } from '../src/shortcuts'

const key = (code: string, mods: Partial<ShortcutKey> = {}): ShortcutKey => ({
  code,
  ctrlKey: true,
  shiftKey: false,
  altKey: false,
  metaKey: false,
  defaultPrevented: false,
  ...mods,
})

describe('menu shortcuts', () => {
  it('maps the Windows/Linux menu accelerators of Electron', () => {
    expect(menuShortcut(key('KeyS'), 'win32')).toBe('siteManager')
    expect(menuShortcut(key('KeyI', { shiftKey: true }), 'linux')).toBe('importSites')
    expect(menuShortcut(key('KeyE', { shiftKey: true }), 'linux')).toBe('exportSites')
    expect(menuShortcut(key('Comma'), 'linux')).toBe('settings')
    expect(menuShortcut(key('KeyR'), 'linux')).toBe('reconnect')
    expect(menuShortcut(key('KeyD'), 'linux')).toBe('disconnect')
    expect(menuShortcut(key('F5', { ctrlKey: false }), 'linux')).toBe('refresh')
    expect(menuShortcut(key('KeyP'), 'linux')).toBe('toggleQueue')
    expect(menuShortcut(key('Period'), 'linux')).toBe('stopAll')
    expect(menuShortcut(key('KeyH', { shiftKey: true }), 'linux')).toBe('toggleHidden')
    expect(menuShortcut(key('KeyC', { shiftKey: true }), 'linux')).toBe('toggleCompare')
    expect(menuShortcut(key('KeyY', { shiftKey: true }), 'linux')).toBe('toggleSync')
    expect(menuShortcut(key('KeyL', { shiftKey: true }), 'linux')).toBe('toggleLog')
    expect(menuShortcut(key('Backquote'), 'linux')).toBe('toggleTerminal')
  })

  it('leaves keys the terminal used to the terminal', () => {
    expect(menuShortcut(key('KeyD', { defaultPrevented: true }), 'linux')).toBeNull()
    expect(menuShortcut(key('KeyC', { shiftKey: true, defaultPrevented: true }), 'win32')).toBeNull()
    // Ctrl+` toggles the terminal even from inside it.
    expect(menuShortcut(key('Backquote', { defaultPrevented: true }), 'linux')).toBe('toggleTerminal')
  })

  it('ignores other keys and modifiers, and leaves macOS to the native menu', () => {
    expect(menuShortcut(key('KeyC'), 'linux')).toBeNull()
    expect(menuShortcut(key('KeyS', { ctrlKey: false }), 'linux')).toBeNull()
    expect(menuShortcut(key('KeyS', { altKey: true }), 'linux')).toBeNull()
    expect(menuShortcut(key('KeyS'), 'darwin')).toBeNull()
    // Ctrl+~ belongs to the program in the terminal.
    expect(menuShortcut(key('Backquote', { shiftKey: true }), 'linux')).toBeNull()
    expect(menuShortcut(key('Backquote'), 'darwin')).toBe('toggleTerminal')
  })
})
