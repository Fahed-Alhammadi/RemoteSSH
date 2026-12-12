import { describe, expect, it } from 'vitest'
import type { FileEntry, TransferItem } from '../src/shared/types'
import { compareListings, keepListed, queueStats, subPath } from '../src/renderer/listing'

const file = (name: string, size: number | null, modified: number | null = null, isDirectory = false): FileEntry => ({
  name, isDirectory, isLink: false, size, modified, permissions: '', owner: '', group: '',
})

describe('subPath', () => {
  it('returns the components below the base', () => {
    expect(subPath('/www', '/www', '/')).toEqual([])
    expect(subPath('/www', '/www/a/b', '/')).toEqual(['a', 'b'])
    expect(subPath('/', '/a', '/')).toEqual(['a'])
    expect(subPath('C:\\Users', 'C:\\Users\\alex', '\\')).toEqual(['alex'])
  })
  it('does not treat a sibling with the same prefix as inside', () => {
    expect(subPath('/www', '/www2', '/')).toBeNull()
    expect(subPath('/www', '/', '/')).toBeNull()
  })
})

describe('keepListed', () => {
  it('keeps the same set when nothing was removed', () => {
    const sel = new Set(['a'])
    expect(keepListed(sel, [file('a', 1), file('b', 1)])).toBe(sel)
  })
  it('drops names that are gone', () => {
    expect([...keepListed(new Set(['a', 'gone']), [file('a', 1)])]).toEqual(['a'])
  })
})

describe('compareListings', () => {
  it('marks lonely, different and newer entries', () => {
    const t = 1_700_000_000_000
    const c = compareListings(
      [file('only-local', 1), file('size', 1), file('newer-here', 5, t + 120_000), file('same-minute', 5, t + 30_000), file('dir', null, null, true)],
      [file('only-remote', 1), file('size', 2), file('newer-here', 5, t), file('same-minute', 5, t), file('dir', null, null, true)],
    )
    expect(Object.fromEntries(c.local)).toEqual({ 'only-local': 'lonely', size: 'different', 'newer-here': 'newer' })
    expect(Object.fromEntries(c.remote)).toEqual({ 'only-remote': 'lonely', size: 'different' })
  })
})

describe('queueStats', () => {
  const item = (status: TransferItem['status'], size: number | null, transferred = 0): TransferItem => ({
    id: status + size, siteID: 's', direction: 'download', localPath: '', remotePath: '', size, status, transferred,
  })
  it('counts queued and running items and the bytes they have left', () => {
    expect(queueStats([item('queued', 100), item('transferring', 100, 40), item('queued', null), item('finished', 999), item('failed', 50)]))
      .toEqual({ pending: 3, bytes: 160 })
  })
})
