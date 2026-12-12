// Pure helpers for the two file panes and the queue summary. No `window` here, so the unit tests can import them.
import type { FileEntry, TransferItem } from '../shared/types'
import type { CompareMark } from './components/FilePane'

/** Path components of `path` below `base`, or null when it is not inside `base` ("/www2" is not inside "/www"). */
export function subPath(base: string, path: string, separator: string): string[] | null {
  if (path === base) return []
  const prefix = base.endsWith(separator) ? base : base + separator
  return path.startsWith(prefix) ? path.slice(prefix.length).split(separator).filter(Boolean) : null
}

/** Keeps the selected names that are still listed (a refresh of the same folder keeps the selection). */
export function keepListed(selection: Set<string>, entries: FileEntry[]): Set<string> {
  if (!selection.size) return selection
  const names = new Set(entries.map((e) => e.name))
  const next = new Set([...selection].filter((n) => names.has(n)))
  return next.size === selection.size ? selection : next
}

export interface Comparison {
  local: Map<string, CompareMark>
  remote: Map<string, CompareMark>
}

/** Directory comparison marks: lonely (only on one side), different size, or newer (more than a minute apart). */
export function compareListings(local: FileEntry[], remote: FileEntry[]): Comparison {
  const l = new Map<string, CompareMark>()
  const r = new Map<string, CompareMark>()
  const remoteByName = new Map(remote.map((e) => [e.name, e]))
  const localNames = new Set<string>()
  for (const le of local) {
    localNames.add(le.name)
    const re = remoteByName.get(le.name)
    if (!re) { l.set(le.name, 'lonely'); continue }
    if (le.isDirectory || re.isDirectory) continue
    if (le.size !== re.size) { l.set(le.name, 'different'); r.set(re.name, 'different'); continue }
    // FTP listings often have minute precision.
    if (le.modified != null && re.modified != null && Math.abs(le.modified - re.modified) > 60_000) {
      if (le.modified > re.modified) l.set(le.name, 'newer')
      else r.set(re.name, 'newer')
    }
  }
  for (const re of remote) if (!localNames.has(re.name)) r.set(re.name, 'lonely')
  return { local: l, remote: r }
}

/** Items still to transfer and the bytes they have left. */
export function queueStats(items: Iterable<TransferItem>): { pending: number; bytes: number } {
  let pending = 0
  let bytes = 0
  for (const i of items) {
    if (i.status === 'queued' || i.status === 'transferring') {
      pending++
      bytes += Math.max(0, (i.size ?? 0) - (i.status === 'transferring' ? i.transferred : 0))
    }
  }
  return { pending, bytes }
}
