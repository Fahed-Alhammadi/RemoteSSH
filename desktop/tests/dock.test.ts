// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from 'vitest'
import { act, createElement } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { makeSite } from '../src/shared/site'
import type { QueueUpdate } from '../src/shared/api'
import type { Site, TransferItem } from '../src/shared/types'
import { fakeApi, setupDom } from './helpers'

const fake = vi.hoisted(() => ({ current: null as unknown as ReturnType<typeof fakeApi>, snapshot: (_: QueueUpdate) => {} }))
vi.mock('../src/api', async () => {
  const { fakeApi } = await import('./helpers')
  fake.current = fakeApi({ queueSnapshot: () => new Promise<QueueUpdate>((r) => (fake.snapshot = r)) })
  return { api: fake.current.api }
})

setupDom()
const { useDock } = await import('../src/useDock')
const { useQueue } = await import('../src/useQueue')
const { ShellSize } = await import('../src/shellSize')
let root: Root

async function hook<T, P>(use: (p: P) => T, props: P) {
  const out = {} as { now: T; with: (p: P) => Promise<void> }
  root = createRoot(document.createElement('div'))
  const C = ({ p }: { p: P }) => ((out.now = use(p)), null)
  out.with = (p) => act(async () => root.render(createElement(C, { p })))
  await out.with(props)
  return out
}
afterEach(() => act(async () => root.unmount()))

describe('Open Terminal Here', () => {
  const site = (id: string, port: number, more: Partial<Site> = {}) => makeSite({ id, host: 'localhost', user: 'root', port, ...more })
  const open = async (first: Site, second: Site) => {
    const dock = await hook((s: Site) => useDock(s, '/', () => {}), first)
    await act(async () => dock.now.openTerminal('/a', false))
    await act(async () => dock.now.setTerminalStatus('connected'))
    await dock.with(second)
    await act(async () => dock.now.openTerminal('/b', true))
    return dock.now.terminal!
  }

  it('changes the folder of the running shell on the same site', async () => {
    expect((await open(site('A', 2221), site('A', 2221))).reuse).toBe(true)
  })

  it('starts a new shell for another site with the same user and host', async () => {
    const terminal = await open(site('A', 2221), site('B', 2222))
    expect(terminal.reuse).toBe(false)
    expect(terminal.label).toBe('root@localhost:2222')
  })

  it('starts a new shell when the site was changed to another server', async () => {
    expect((await open(site('A', 22), site('A', 22, { host: 'other' }))).reuse).toBe(false)
  })
})

describe('size of the shell', () => {
  const make = () => {
    vi.useFakeTimers()
    const send = vi.fn()
    return { send, size: new ShellSize(send) }
  }
  afterEach(() => vi.useRealTimers())

  it('sends the size the terminal grew to while the shell was starting', async () => {
    const { send, size } = make()
    size.changed(80, 1)
    size.changed(80, 14)
    size.opened(7, 80, 1)
    vi.runAllTimers()
    expect(send.mock.calls).toEqual([[7, 80, 14]])
  })

  it('sends one change for a whole drag, and none for a size the shell has', async () => {
    const { send, size } = make()
    size.opened(7, 80, 10)
    for (let rows = 11; rows <= 20; rows++) size.changed(80, rows)
    vi.runAllTimers()
    size.changed(80, 20)
    vi.runAllTimers()
    expect(send.mock.calls).toEqual([[7, 80, 20]])
    size.changed(80, 30)
    size.closed()
    vi.runAllTimers()
    expect(send).toHaveBeenCalledTimes(1)
  })
})

describe('transfer queue', () => {
  it('does not let the first snapshot undo newer updates', async () => {
    const item = (id: string, transferred: number) => ({ id, transferred, status: 'transferring' }) as TransferItem
    const queue = await hook(() => useQueue(), null)
    await fake.current.emit('onQueue', { upserts: [item('a', 9)], removed: ['b'], processing: true })
    await act(async () => fake.snapshot({ upserts: [item('a', 1), item('b', 1), item('c', 1)], removed: [], processing: true }))
    expect(queue.now.items.map((i) => [i.id, i.transferred]).sort()).toEqual([['a', 9], ['c', 1]])
  })
})
