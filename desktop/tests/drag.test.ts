// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createElement, useRef } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { act } from 'react'
import type { FileEntry } from '../src/shared/types'

// The webview's native file drop is mocked: tests hand it events the way Tauri would.
type DropHandler = (e: { payload: unknown }) => void
const webview = vi.hoisted(() => ({ handlers: [] as DropHandler[] }))
vi.mock('@tauri-apps/api/webview', () => ({
  getCurrentWebview: () => ({
    onDragDropEvent: (h: DropHandler) => {
      webview.handlers.push(h)
      return Promise.resolve(() => (webview.handlers = webview.handlers.filter((x) => x !== h)))
    },
  }),
}))

// The page zoom arrives as `event:zoom` from the View menu.
type EventHandler = (e: { payload: unknown }) => void
const events = vi.hoisted(() => ({ handlers: new Map<string, EventHandler[]>() }))
vi.mock('@tauri-apps/api/event', () => ({
  listen: (name: string, h: EventHandler) => {
    events.handlers.set(name, [...(events.handlers.get(name) ?? []), h])
    return Promise.resolve(() => {})
  },
}))
const platform = vi.hoisted(() => ({ name: 'win32' }))
vi.mock('../src/api', () => ({
  api: {
    get platform() {
      return platform.name
    },
  },
}))

const { cancelDrag, dropPointToCss, isOwnPayload, startDrag, useDropTarget, useExternalDrop } = await import('../src/drag')
type OwnDragPayload = import('../src/drag').OwnDragPayload

;(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true

const entry: FileEntry = {
  name: 'notes.txt',
  isDirectory: false,
  isLink: false,
  size: 12,
  modified: 0,
  permissions: '-rw-r--r--',
  owner: '',
  group: '',
}
const payload = (): OwnDragPayload => ({ side: 'remote', dir: '/srv/data', entries: [entry] })

function pointer(type: string, target: EventTarget, x: number, y: number, extra: PointerEventInit = {}) {
  const e = new PointerEvent(type, { bubbles: true, cancelable: true, clientX: x, clientY: y, pointerId: 1, isPrimary: true, button: 0, buttons: type === 'pointerup' ? 0 : 1, ...extra })
  target.dispatchEvent(e)
  return e
}

let root: Root
let host: HTMLDivElement
let source: HTMLDivElement
const dropped: { payload: OwnDragPayload; at: Element }[] = []
const over: (Element | null)[] = []
let accept = (_: OwnDragPayload) => true

function Target() {
  const ref = useRef<HTMLDivElement>(null)
  useDropTarget(ref, (p) => accept(p), (p, at) => dropped.push({ payload: p, at }), (_p, at) => over.push(at))
  return createElement('div', { ref, id: 'target' }, createElement('span', { id: 'inner' }, 'drop here'))
}

beforeEach(async () => {
  dropped.length = 0
  over.length = 0
  accept = () => true
  host = document.createElement('div')
  source = document.createElement('div')
  document.body.append(source, host)
  root = createRoot(host)
  await act(async () => root.render(createElement(Target)))
})

afterEach(async () => {
  cancelDrag()
  await act(async () => root.unmount())
  document.body.replaceChildren()
})

const inner = () => document.getElementById('inner')!

describe('pointer drag', () => {
  it('does not start below 4 px', () => {
    startDrag(pointer('pointerdown', source, 100, 100), payload(), 'notes.txt')
    pointer('pointermove', inner(), 102, 102)
    expect(document.querySelector('.drag-preview')).toBeNull()
    pointer('pointerup', inner(), 102, 102)
    expect(dropped).toHaveLength(0)
  })

  it('starts above 4 px and drops on the target under the pointer', () => {
    const p = payload()
    startDrag(pointer('pointerdown', source, 100, 100), p, 'notes.txt')
    pointer('pointermove', inner(), 110, 100)
    expect(document.querySelector('.drag-preview')?.textContent).toBe('notes.txt')
    expect(over.at(-1)).toBe(inner())
    pointer('pointerup', inner(), 110, 100)
    expect(dropped).toHaveLength(1)
    expect(dropped[0].payload).toBe(p)
    expect(dropped[0].at).toBe(inner())
    expect(over.at(-1)).toBeNull()
    expect(document.querySelector('.drag-preview')).toBeNull()
  })

  it('suppresses the click that follows a drag', () => {
    const clicked = vi.fn()
    inner().addEventListener('click', clicked)
    startDrag(pointer('pointerdown', source, 100, 100), payload(), 'notes.txt')
    pointer('pointermove', inner(), 120, 100)
    pointer('pointerup', inner(), 120, 100)
    inner().click()
    expect(clicked).not.toHaveBeenCalled()
  })

  it('Escape cancels the drag', () => {
    startDrag(pointer('pointerdown', source, 100, 100), payload(), 'notes.txt')
    pointer('pointermove', inner(), 120, 100)
    const esc = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })
    document.body.dispatchEvent(esc)
    expect(esc.defaultPrevented).toBe(true)
    expect(document.querySelector('.drag-preview')).toBeNull()
    expect(over.at(-1)).toBeNull()
    pointer('pointerup', inner(), 120, 100)
    expect(dropped).toHaveLength(0)
  })

  it('a released button seen mid-move cancels instead of dropping', () => {
    startDrag(pointer('pointerdown', source, 100, 100), payload(), 'notes.txt')
    pointer('pointermove', inner(), 120, 100)
    pointer('pointermove', inner(), 125, 100, { buttons: 0 })
    pointer('pointerup', inner(), 125, 100)
    expect(dropped).toHaveLength(0)
  })

  it('does not drop on a target that refuses the payload', () => {
    accept = () => false
    startDrag(pointer('pointerdown', source, 100, 100), payload(), 'notes.txt')
    pointer('pointermove', inner(), 120, 100)
    pointer('pointerup', inner(), 120, 100)
    expect(dropped).toHaveLength(0)
    expect(over.filter(Boolean)).toHaveLength(0)
  })

  it('ignores secondary buttons', () => {
    startDrag(pointer('pointerdown', source, 100, 100, { button: 2, buttons: 2 }), payload(), 'notes.txt')
    pointer('pointermove', inner(), 140, 100, { buttons: 2 })
    pointer('pointerup', inner(), 140, 100)
    expect(document.querySelector('.drag-preview')).toBeNull()
    expect(dropped).toHaveLength(0)
  })
})

describe('payload origin', () => {
  it('never accepts a payload not created by startDrag', () => {
    const forged = payload()
    expect(isOwnPayload(forged)).toBe(false)
    expect(isOwnPayload(JSON.parse(JSON.stringify(forged)))).toBe(false)
    // Pointer events alone (from a page script or another app) never carry a payload to a target.
    pointer('pointerdown', source, 100, 100)
    pointer('pointermove', inner(), 140, 100)
    pointer('pointerup', inner(), 140, 100)
    expect(dropped).toHaveLength(0)
  })

  it('accepts only the exact object startDrag was given, not a copy of it', () => {
    const p = payload()
    startDrag(pointer('pointerdown', source, 100, 100), p, 'notes.txt')
    expect(isOwnPayload(p)).toBe(true)
    expect(isOwnPayload({ ...p })).toBe(false)
  })
})

describe('external file drop', () => {
  function External(props: { accepts: () => boolean }) {
    const ref = useRef<HTMLDivElement>(null)
    useExternalDrop(ref, props.accepts, (at) => over.push(at), (paths, at) => dropped.push({ payload: { side: 'local', dir: '', entries: paths.map((name) => ({ ...entry, name })) }, at }))
    return createElement('div', { ref, id: 'ext' }, createElement('span', { id: 'ext-inner' }))
  }

  async function mount(accepts: boolean) {
    await act(async () => root.render(createElement(External, { accepts: () => accepts })))
    // The subscription resolves asynchronously, like Tauri's listen.
    await act(async () => {})
  }

  const send = (payload: unknown) => webview.handlers.forEach((h) => h({ payload }))

  it('delivers the paths of a drop over an accepting target', async () => {
    await mount(true)
    const at = document.getElementById('ext-inner')!
    document.elementFromPoint = vi.fn(() => at)
    send({ type: 'enter', paths: ['/tmp/a.txt'], position: { x: 20, y: 20 } })
    expect(over.at(-1)).toBe(at)
    send({ type: 'drop', paths: ['/tmp/a.txt', '/tmp/b.txt'], position: { x: 20, y: 20 } })
    expect(dropped.map((d) => d.payload.entries.map((e) => e.name))).toEqual([['/tmp/a.txt', '/tmp/b.txt']])
    expect(over.at(-1)).toBeNull()
  })

  it('ignores a drop over a target that refuses it, and a drop elsewhere', async () => {
    await mount(false)
    document.elementFromPoint = vi.fn(() => document.getElementById('ext-inner'))
    send({ type: 'drop', paths: ['/tmp/a.txt'], position: { x: 20, y: 20 } })
    await mount(true)
    document.elementFromPoint = vi.fn(() => source)
    send({ type: 'drop', paths: ['/tmp/a.txt'], position: { x: 20, y: 20 } })
    expect(dropped).toHaveLength(0)
  })

  it('hit-tests in CSS pixels, with the zoom the View menu sent', async () => {
    await mount(true)
    const hit = vi.fn(() => document.getElementById('ext-inner'))
    document.elementFromPoint = hit
    platform.name = 'linux'
    Object.defineProperty(window, 'devicePixelRatio', { value: 2, configurable: true })
    events.handlers.get('event:zoom')!.forEach((h) => h({ payload: 1.5 }))
    send({ type: 'drop', paths: ['/tmp/a.txt'], position: { x: 30, y: 60 } })
    expect(hit).toHaveBeenCalledWith(20, 40)
    events.handlers.get('event:zoom')!.forEach((h) => h({ payload: 1 }))
    Object.defineProperty(window, 'devicePixelRatio', { value: 1, configurable: true })
    platform.name = 'win32'
  })
})

// wry 0.58 reports the drop position differently per platform (tauri-runtime-wry wraps each as-is):
// WebView2 in physical client pixels, WKWebView in points, WebKitGTK in logical widget pixels.
describe('dropPointToCss', () => {
  const at = { x: 300, y: 150 }
  it('Windows: physical pixels over devicePixelRatio, which already includes the zoom', () => {
    expect(dropPointToCss(at, 'win32', 2, 1)).toEqual({ x: 150, y: 75 })
    expect(dropPointToCss(at, 'win32', 2.5, 1.25)).toEqual({ x: 120, y: 60 })
  })
  it('macOS: points are CSS pixels at zoom 1, whatever the screen scale', () => {
    expect(dropPointToCss(at, 'darwin', 2, 1)).toEqual({ x: 300, y: 150 })
    expect(dropPointToCss(at, 'darwin', 2, 1.5)).toEqual({ x: 200, y: 100 })
  })
  it('Linux: logical pixels are CSS pixels at zoom 1, whatever the screen scale', () => {
    expect(dropPointToCss(at, 'linux', 2, 1)).toEqual({ x: 300, y: 150 })
    expect(dropPointToCss(at, 'linux', 1, 0.5)).toEqual({ x: 600, y: 300 })
  })
})
