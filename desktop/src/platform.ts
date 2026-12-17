import { api } from './api'

/** Local path separator. */
export const sep = api.platform === 'win32' ? '\\' : '/'
export const joinLocal = (dir: string, name: string) => (dir === '' ? name : dir.endsWith(sep) ? dir + name : dir + sep + name)
export const trashName = api.platform === 'win32' ? 'Recycle Bin' : 'Trash'
export const revealLabel = api.platform === 'win32' ? 'Show in Explorer' : 'Show in File Manager'
/** Shortcut modifier as shown in tooltips. */
export const mod = api.platform === 'darwin' ? '⌘' : 'Ctrl+'
