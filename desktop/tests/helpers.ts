import { act } from 'react'

/** A stand-in for the Tauri bridge: every call resolves to nothing unless `over` says otherwise. */
export function fakeApi(over: Record<string, unknown> = {}) {
  const listeners = new Map<string, Set<(...a: unknown[]) => void>>()
  const calls: [string, unknown[]][] = []
  const api = new Proxy(over, {
    get(target, name: string) {
      if (name === 'platform') return target.platform ?? 'linux'
      if (/^on[A-Z]/.test(name)) {
        return (cb: (...a: unknown[]) => void) => {
          const set = listeners.get(name) ?? new Set()
          listeners.set(name, set.add(cb))
          return () => void set.delete(cb)
        }
      }
      return (...args: unknown[]) => {
        calls.push([name, args])
        const f = target[name]
        return typeof f === 'function' ? f(...args) : Promise.resolve(f)
      }
    },
  })
  return {
    api,
    calls: (name: string) => calls.filter(([n]) => n === name).map(([, a]) => a),
    reset: () => void calls.splice(0),
    emit: (name: string, ...a: unknown[]) => act(async () => listeners.get(name)?.forEach((cb) => cb(...a))),
  }
}

/** Types into a React input as a user does. */
export const type = (input: Element, value: string) =>
  act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(input, value)
    input.dispatchEvent(new Event('input', { bubbles: true }))
  })

export const click = (el: Element | null | undefined) =>
  act(async () => {
    if (!el) throw new Error('nothing to click')
    ;(el as HTMLElement).click()
  })

export const button = (text: string) => [...document.querySelectorAll('button')].find((b) => (b.getAttribute('aria-label') ?? b.textContent)?.trim() === text)

export function setupDom() {
  ;(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true
  globalThis.ResizeObserver ??= class {
    observe() {}
    disconnect() {}
    unobserve() {}
  } as unknown as typeof ResizeObserver
}
