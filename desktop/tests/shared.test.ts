import { readFileSync } from 'node:fs'
import { describe, expect, it } from 'vitest'
import { displayAddress, makeSite, parseQuickConnect } from '../src/shared/site'
import { fileType, Permissions } from '../src/shared/util'

describe('site addresses', () => {
  it('can be pasted back into quickconnect', () => {
    for (const site of [
      makeSite({ host: '2001:db8::1', user: 'alex' }),
      makeSite({ host: 'h', user: 'alex@example.com', port: 2222 }),
      makeSite({ host: 'h', user: 'u', serverProtocol: 'ftp', encryption: 'requireExplicit' }),
      makeSite({ host: 'h', user: 'u', serverProtocol: 'ftp', encryption: 'requireImplicit' }),
    ]) {
      const back = parseQuickConnect(displayAddress(site), '', '', '').site
      expect(back).toMatchObject({ host: site.host, user: site.user, serverProtocol: site.serverProtocol, encryption: site.encryption })
    }
    expect(displayAddress(makeSite({ host: '2001:db8::1', user: 'alex' }))).toBe('sftp://alex@[2001:db8::1]:22')
  })
})

describe('permissions', () => {
  it('keep setuid, setgid and sticky', () => {
    for (const [mode, text] of [[0o4755, '-rwsr-xr-x'], [0o2755, '-rwxr-sr-x'], [0o1777, '-rwxrwxrwt'], [0o7000, '---S--S--T']] as const) {
      expect(Permissions.symbolic(0o100000 | mode)).toBe(text)
      expect(Permissions.bits(text)).toBe(mode)
      expect(Permissions.octal(mode)).toBe(mode.toString(8))
    }
    expect(Permissions.octal(0o755)).toBe('755')
    expect(Permissions.octal(0o7)).toBe('007')
  })
})

describe('file types', () => {
  it('has no empty type for a name that ends in a dot', () => {
    expect(fileType('notes.', false)).toBe('File')
    expect(fileType('notes.txt', false)).toBe('TXT-file')
  })
})

it('every event of the core has a name both sides use', () => {
  const read = (p: string) => readFileSync(new URL(p, import.meta.url), 'utf8')
  const names = (s: string) => new Set([...s.matchAll(/["'](event:[\w-]+)["']/g)].map((m) => m[1]))
  const ui = names(read('../src/shared/api.ts'))
  const core = names(read('../src-tauri/src/controller.rs').split('#[cfg(test)]')[0])
  expect([...ui].filter((n) => !core.has(n))).toEqual([])
  expect([...core].filter((n) => !ui.has(n))).toEqual([])
})
