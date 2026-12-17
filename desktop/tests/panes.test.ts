// @vitest-environment jsdom
// FilePane wired to drag.ts: pane-to-pane drags and external file drops, with synthetic events.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { act, createElement } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { Laptop, Server } from 'lucide-react'
import type { FileEntry } from '../src/shared/types'

type DropHandler = (e: { payload: unknown }) => void
const webview = vi.hoisted(() => ({ handlers: [] as DropHandler[] }))
vi.mock('@tauri-apps/api/webview', () => ({
  getCurrentWebview: () => ({
    onDragDropEvent: (h: DropHandler) => {
      webview.handlers.push(h)
      return Promise.resolve(() => {})
    },
  }),
}))
vi.mock('@tauri-apps/api/event', () => ({ listen: () => Promise.resolve(() => {}) }))
// The Tauri bridge needs the webview; FilePane only reads the platform.
vi.mock('../src/api', () => ({ api: { platform: 'linux' } }))

const { FilePane } = await import('../src/components/FilePane')
const { cancelDrag } = await import('../src/drag')

;(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true
globalThis.ResizeObserver ??= class {
  observe() {}
  disconnect() {}
  unobserve() {}
} as unknown as typeof ResizeObserver

const file = (name: string, isDirectory = false): FileEntry => ({
  name,
  isDirectory,
  isLink: false,
  size: isDirectory ? null : 10,
  modified: 0,
  permissions: '',
  owner: '',
  group: '',
})

let root: Root
const drops: { side: string; payload: unknown; dir: string | null }[] = []

function pane(side: 'local' | 'remote', entries: FileEntry[], path: string) {
  return createElement(FilePane, {
    side,
    title: side,
    icon: side === 'local' ? Laptop : Server,
    path,
    canGoUp: false,
    entries,
    showHidden: true,
    comparison: null,
    selection: new Set<string>(),
    onSelection: () => {},
    onNavigate: async () => true,
    onUp: () => {},
    onRefresh: () => {},
    onOpen: () => {},
    onDrop: (payload, dir) => drops.push({ side, payload, dir }),
    onDelete: () => {},
    onRename: () => {},
    menu: () => [],
  })
}

beforeEach(async () => {
  drops.length = 0
  const host = document.createElement('div')
  document.body.append(host)
  root = createRoot(host)
  await act(async () =>
    root.render([
      createElement('div', { key: 'l', id: 'local' }, pane('local', [file('inbox', true), file('a.txt')], '/home/demo')),
      createElement('div', { key: 'r', id: 'remote' }, pane('remote', [file('notes.txt'), file('www', true)], '/srv')),
    ]),
  )
  await act(async () => {})
})

afterEach(async () => {
  cancelDrag()
  await act(async () => root.unmount())
  document.body.replaceChildren()
})

const row = (side: string, name: string) =>
  [...document.querySelectorAll(`#${side} [role="row"]`)].find((r) => r.textContent?.startsWith(name))!
const rows = (side: string) => document.querySelector(`#${side} [role="rowgroup"]`)!

async function pointer(type: string, target: Element, x: number, y: number) {
  await act(async () => {
    target.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, clientX: x, clientY: y, pointerId: 1, isPrimary: true, button: 0, buttons: type === 'pointerup' ? 0 : 1 }))
  })
}

describe('FilePane drag and drop', () => {
  it('drags a remote file onto a local folder row as a download into that folder', async () => {
    await pointer('pointerdown', row('remote', 'notes.txt'), 500, 50)
    await pointer('pointermove', row('local', 'inbox'), 100, 50)
    expect(row('local', 'inbox').className).toContain('drop')
    await pointer('pointerup', row('local', 'inbox'), 100, 50)
    expect(drops).toEqual([{ side: 'local', payload: { side: 'remote', dir: '/srv', entries: [file('notes.txt')] }, dir: 'inbox' }])
    expect(row('local', 'inbox').className).not.toContain('drop')
  })

  it('drags a local file onto the remote pane itself as an upload to its folder', async () => {
    await pointer('pointerdown', row('local', 'a.txt'), 100, 50)
    await pointer('pointermove', rows('remote'), 500, 300)
    await pointer('pointerup', rows('remote'), 500, 300)
    expect(drops).toHaveLength(1)
    expect(drops[0]).toMatchObject({ side: 'remote', dir: null })
  })

  it('ignores a drop on the pane the drag came from', async () => {
    await pointer('pointerdown', row('remote', 'notes.txt'), 500, 50)
    await pointer('pointermove', row('remote', 'www'), 500, 80)
    await pointer('pointerup', row('remote', 'www'), 500, 80)
    expect(drops).toHaveLength(0)
  })

  it('uploads files dropped from the file manager on the remote pane, and ignores them on the local pane', async () => {
    const send = (payload: unknown) => webview.handlers.forEach((h) => h({ payload }))
    document.elementFromPoint = () => row('local', 'inbox')
    send({ type: 'drop', paths: ['/tmp/x.txt'], position: { x: 10, y: 10 } })
    expect(drops).toHaveLength(0)
    document.elementFromPoint = () => row('remote', 'www')
    await act(async () => send({ type: 'drop', paths: ['/tmp/x.txt'], position: { x: 10, y: 10 } }))
    expect(drops).toEqual([{ side: 'remote', payload: { osPaths: ['/tmp/x.txt'] }, dir: 'www' }])
  })
})
