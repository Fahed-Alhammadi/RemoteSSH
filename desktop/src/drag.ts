// In-app drag and drop with pointer events, and the webview's native file drop.
//
// On Windows, Tauri's native file drop (needed for files dragged in from Explorer or a file manager) turns off
// HTML5 drag and drop inside the webview, so drags between panes and onto the terminal are done here by hand.
//
// Only a drag started by `startDrag` in this window ever reaches a drop target: the payload lives in this
// module and nothing in the DOM, a page or another app can hand one in. External drops carry file system paths
// from Tauri's drag-drop event only.
import { useEffect, useRef, type RefObject } from 'react'
import { listen as listenEvent } from '@tauri-apps/api/event'
import { getCurrentWebview } from '@tauri-apps/api/webview'
import { api } from './api'
import type { FileEntry } from './shared/types'

/** What a pane drag carries: the files and the folder they are in. */
export interface OwnDragPayload {
  side: 'local' | 'remote'
  dir: string
  entries: FileEntry[]
}

/** A drag starts once the pointer has moved this far (px) with the button down. */
const THRESHOLD = 4

interface Target {
  accepts: (p: OwnDragPayload) => boolean
  onDrop: (p: OwnDragPayload, at: Element) => void
  onOver?: (p: OwnDragPayload, at: Element | null) => void
}

/** Registered drop targets by their element; the innermost one under the pointer wins. */
type Holder = { current: Target }
const targets = new Map<Element, Holder>()
/** Payloads `startDrag` was given. Only these are ever delivered. */
const issued = new WeakSet<object>()

/** True only for the exact object a `startDrag` call in this window was given. */
export const isOwnPayload = (p: unknown): p is OwnDragPayload => typeof p === 'object' && p !== null && issued.has(p)

interface Drag {
  payload: OwnDragPayload
  pointerId: number
  x: number
  y: number
  preview: string
  started: boolean
  ghost: HTMLElement | null
  over: { target: Holder; at: Element } | null
  stop: () => void
}

let drag: Drag | null = null

function targetAt(el: Element | null, payload: OwnDragPayload): { target: Holder; at: Element } | null {
  if (!el) return null
  for (let node: Element | null = el; node; node = node.parentElement) {
    const t = targets.get(node)
    if (t) return t.current.accepts(payload) ? { target: t, at: el } : null
  }
  return null
}

/** The element under the pointer. The drag preview never takes pointer events, so it is never hit. */
function hit(e: PointerEvent): Element | null {
  const el = typeof document.elementFromPoint === 'function' ? document.elementFromPoint(e.clientX, e.clientY) : null
  return el ?? (e.target instanceof Element ? e.target : null)
}

function setOver(d: Drag, next: { target: Holder; at: Element } | null) {
  if (d.over && d.over.target !== next?.target) d.over.target.current.onOver?.(d.payload, null)
  d.over = next
  next?.target.current.onOver?.(d.payload, next.at)
  document.documentElement.classList.toggle('drop-ok', !!next)
}

/** Swallows the click the browser sends after a drag ends, as an HTML5 drag would. */
function swallowNextClick() {
  const swallow = (e: Event) => {
    e.preventDefault()
    e.stopPropagation()
  }
  window.addEventListener('click', swallow, { capture: true, once: true })
  setTimeout(() => window.removeEventListener('click', swallow, { capture: true }), 0)
}

function end(d: Drag, drop: boolean) {
  if (drag !== d) return
  drag = null
  d.stop()
  const over = d.over
  if (d.started) {
    setOver(d, null)
    d.ghost?.remove()
    document.documentElement.classList.remove('dragging', 'drop-ok')
    swallowNextClick()
  }
  if (drop && d.started && over) over.target.current.onDrop(d.payload, over.at)
}

/** Ends a drag in progress without dropping (Escape, window blur, tests). */
export function cancelDrag() {
  if (drag) end(drag, false)
}

/**
 * Call from a primary-button `pointerdown`. Nothing happens until the pointer moves `THRESHOLD` px; then a
 * preview follows the pointer and drop targets under it are offered the payload. Escape cancels.
 */
export function startDrag(e: PointerEvent, payload: OwnDragPayload, preview: string): void {
  if (e.button !== 0 || !e.isPrimary) return
  cancelDrag()
  issued.add(payload)

  const move = (ev: PointerEvent) => {
    if (ev.pointerId !== d.pointerId) return
    // The button was released where we could not see it (outside the window): give up, never drop.
    if (ev.buttons === 0) return end(d, false)
    if (!d.started) {
      if (Math.hypot(ev.clientX - d.x, ev.clientY - d.y) < THRESHOLD) return
      d.started = true
      const ghost = document.createElement('div')
      ghost.className = 'drag-preview'
      ghost.textContent = d.preview
      document.body.append(ghost)
      d.ghost = ghost
      document.documentElement.classList.add('dragging')
    }
    ev.preventDefault()
    d.ghost?.style.setProperty('transform', `translate(${ev.clientX + 12}px, ${ev.clientY + 12}px)`)
    setOver(d, targetAt(hit(ev), d.payload))
  }
  const up = (ev: PointerEvent) => {
    if (ev.pointerId !== d.pointerId) return
    if (d.started) setOver(d, targetAt(hit(ev), d.payload))
    end(d, true)
  }
  const cancel = (ev: PointerEvent) => ev.pointerId === d.pointerId && end(d, false)
  const key = (ev: KeyboardEvent) => {
    if (ev.key !== 'Escape') return
    // Escape ends the drag only; it does not also close a dialog or clear a filter.
    if (d.started) {
      ev.preventDefault()
      ev.stopPropagation()
    }
    end(d, false)
  }
  const blur = () => end(d, false)

  const d: Drag = {
    payload,
    pointerId: e.pointerId,
    x: e.clientX,
    y: e.clientY,
    preview,
    started: false,
    ghost: null,
    over: null,
    stop: () => {
      window.removeEventListener('pointermove', move, true)
      window.removeEventListener('pointerup', up, true)
      window.removeEventListener('pointercancel', cancel, true)
      window.removeEventListener('keydown', key, true)
      window.removeEventListener('blur', blur)
    },
  }
  drag = d
  window.addEventListener('pointermove', move, true)
  window.addEventListener('pointerup', up, true)
  window.addEventListener('pointercancel', cancel, true)
  window.addEventListener('keydown', key, true)
  window.addEventListener('blur', blur)
}

/**
 * Makes `ref`'s element a drop target for in-app drags. `onOver` reports the element under the pointer while
 * an accepted drag is over the target, then `null` when it leaves or ends; `onDrop` gets the element dropped on.
 */
export function useDropTarget(
  ref: RefObject<Element | null>,
  accepts: (p: OwnDragPayload) => boolean,
  onDrop: (p: OwnDragPayload, at: Element) => void,
  onOver?: (p: OwnDragPayload, at: Element | null) => void,
): void {
  const handlers = useRef<Target>({ accepts, onDrop, onOver })
  // Runs after every render: the handlers change, and so can the element (a pane's list is behind a placeholder).
  useEffect(() => {
    handlers.current = { accepts: (p) => isOwnPayload(p) && accepts(p), onDrop, onOver }
    const el = ref.current
    if (!el) return
    targets.set(el, handlers)
    return () => {
      if (targets.get(el) === handlers) targets.delete(el)
    }
  })
}

// MARK: External drops (files from Explorer, a file manager or Finder)

interface ExternalTarget {
  accepts: () => boolean
  onOver: (at: Element | null) => void
  onDrop: (paths: string[], at: Element) => void
}

type ExternalHolder = { current: ExternalTarget }
const external = new Map<Element, ExternalHolder>()
let externalOver: ExternalHolder | null = null
/** One listener for the window's lifetime, added when the first target registers. */
let listening = false
/** The page zoom set from the View menu (`event:zoom`, sent by menu.rs); 1 until it changes. */
let pageZoom = 1
let zoomListening = false

type NativeDrop =
  | { type: 'enter'; paths: string[]; position: { x: number; y: number } }
  | { type: 'over'; position: { x: number; y: number } }
  | { type: 'drop'; paths: string[]; position: { x: number; y: number } }
  | { type: 'leave' }

/**
 * A native drop position in CSS pixels. Tauri labels it physical, but wry 0.58 passes each platform's own
 * coordinates through unscaled: WebView2 gives physical client pixels (`ScreenToClient`), so divide by
 * devicePixelRatio, which there includes the page zoom; WKWebView gives points and WebKitGTK logical widget
 * pixels, both taken before the page zoom, so divide by the zoom only.
 */
export function dropPointToCss(
  position: { x: number; y: number },
  platform: string,
  devicePixelRatio: number,
  zoom: number,
): { x: number; y: number } {
  const scale = (platform === 'win32' ? devicePixelRatio : zoom) || 1
  return { x: position.x / scale, y: position.y / scale }
}

function externalAt(position: { x: number; y: number }): { target: ExternalHolder; at: Element } | null {
  const p = dropPointToCss(position, api.platform, window.devicePixelRatio, pageZoom)
  const el = document.elementFromPoint(p.x, p.y)
  for (let node: Element | null = el; node; node = node.parentElement) {
    const t = external.get(node)
    if (t) return t.current.accepts() ? { target: t, at: el! } : null
  }
  return null
}

function onNative(e: NativeDrop) {
  const next = e.type === 'leave' ? null : externalAt(e.position)
  if (externalOver && externalOver !== next?.target) externalOver.current.onOver(null)
  externalOver = next?.target ?? null
  if (e.type === 'drop') {
    externalOver = null
    if (!next) return
    next.target.current.onOver(null)
    const paths = e.paths.filter((p) => typeof p === 'string' && p !== '')
    if (paths.length) next.target.current.onDrop(paths, next.at)
  } else if (next) {
    next.target.current.onOver(next.at)
  }
}

function listen() {
  if (listening) return
  listening = true
  getCurrentWebview()
    .onDragDropEvent((e) => onNative(e.payload as NativeDrop))
    .catch((err: unknown) => {
      // Try again when the next target registers.
      listening = false
      console.error('File drops from outside the app are unavailable:', err)
    })
  if (zoomListening) return
  zoomListening = true
  listenEvent<number>('event:zoom', (e) => {
    if (typeof e.payload === 'number' && e.payload > 0) pageZoom = e.payload
  }).catch((err: unknown) => {
    zoomListening = false
    console.error('Page zoom changes are not tracked:', err)
  })
}

/**
 * Makes `ref`'s element a target for files dropped from outside the app. `paths` are the file system paths
 * Tauri reports; `onOver` reports the element under the pointer, then `null`.
 */
export function useExternalDrop(
  ref: RefObject<Element | null>,
  accepts: () => boolean,
  onOver: (at: Element | null) => void,
  onDrop: (paths: string[], at: Element) => void,
): void {
  const handlers = useRef<ExternalTarget>({ accepts, onOver, onDrop })
  useEffect(() => {
    handlers.current = { accepts, onOver, onDrop }
    const el = ref.current
    if (!el) return
    external.set(el, handlers)
    listen()
    return () => {
      if (external.get(el) === handlers) external.delete(el)
    }
  })
}
