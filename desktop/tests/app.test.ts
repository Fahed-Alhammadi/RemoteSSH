// @vitest-environment jsdom
// The whole window on a fake backend: shortcuts, questions, quickconnect.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { act, createElement } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { makeSite } from '../src/shared/site'
import { defaultSettings } from '../src/shared/types'
import { button, fakeApi, setupDom, type } from './helpers'

const site = makeSite({ id: 'A', name: 'Demo', host: 'demo.example.com', user: 'alex' })
let quickConnect: () => Promise<unknown>
const fake = vi.hoisted(() => ({ current: null as unknown as ReturnType<typeof fakeApi> }))
vi.mock('@tauri-apps/api/webview', () => ({ getCurrentWebview: () => ({ onDragDropEvent: () => Promise.resolve(() => {}) }) }))
vi.mock('@tauri-apps/api/event', () => ({ listen: () => Promise.resolve(() => {}) }))
vi.mock('@tauri-apps/api/app', () => ({ getVersion: () => Promise.resolve('1.0.0') }))
vi.mock('../src/components/AboutDialog', () => ({ AboutDialog: () => null }))
vi.mock('../src/api', async () => {
  const { fakeApi } = await import('./helpers')
  fake.current = fakeApi({
    getSites: async () => ({ sites: [site], withPassword: [], canStorePasswords: true }),
    getSettings: async () => defaultSettings,
    homeDir: async () => '/home/alex',
    listLocal: async (path: string) => ({ path, parent: '/', entries: [] }),
    queueSnapshot: async () => ({ upserts: [], removed: [], processing: true }),
    quickConnect: () => quickConnect(),
  })
  return { api: fake.current.api }
})

setupDom()
const { App } = await import('../src/App')
let root: Root

beforeEach(async () => {
  fake.current.reset()
  const host = document.createElement('div')
  document.body.append(host)
  root = createRoot(host)
  await act(async () => root.render(createElement(App)))
})
afterEach(async () => {
  await act(async () => root.unmount())
  document.body.replaceChildren()
})

const press = async (code: string, on: EventTarget = document.body) => {
  const e = new KeyboardEvent('keydown', { code, ctrlKey: true, bubbles: true, cancelable: true })
  await act(async () => void on.dispatchEvent(e))
  return e
}
const dialogs = () => [...document.querySelectorAll('[role=dialog]')].map((d) => d.getAttribute('aria-label'))
const password = { kind: 'password', title: 'Enter password', message: 'Password:' }

describe('shortcuts and open dialogs', () => {
  it('leaves an open dialog and its edits alone, and still keeps the key from the web view', async () => {
    await fake.current.emit('onMenu', 'settings')
    expect(dialogs()).toEqual(['Settings'])
    expect((await press('KeyS')).defaultPrevented).toBe(true)
    await press('KeyD')
    await fake.current.emit('onMenu', 'siteManager') // the native menu of the Mac
    expect(dialogs()).toEqual(['Settings'])
    expect(fake.current.calls('disconnect')).toHaveLength(0)
  })

  it('works again once the dialog is closed', async () => {
    await fake.current.emit('onMenu', 'settings')
    await act(async () => button('Cancel')!.click())
    await press('KeyS')
    expect(dialogs()).toEqual(['Site Manager'])
  })
})

describe('questions of the core', () => {
  it('takes away a question that no longer matters and shows the next one', async () => {
    await fake.current.emit('onPrompt', { id: 1, request: { ...password, title: 'First' } })
    await fake.current.emit('onPrompt', { id: 2, request: { ...password, title: 'Second' } })
    expect(dialogs()).toEqual(['First'])
    await fake.current.emit('onPromptDismiss', 1)
    expect(dialogs()).toEqual(['Second'])
    expect(fake.current.calls('answerPrompt')).toHaveLength(0)
  })

  it('keeps the caret where it is when the window gets the focus back', async () => {
    await fake.current.emit('onPrompt', { id: 1, request: { kind: 'text', title: 'Rename', message: 'Name', initial: 'photo.jpg' } })
    const input = document.querySelector<HTMLInputElement>('[role=dialog] input')!
    expect([input.selectionStart, input.selectionEnd]).toEqual([0, 5])
    input.setSelectionRange(2, 2)
    await act(async () => {
      input.blur()
      input.focus()
    })
    expect([input.selectionStart, input.selectionEnd]).toEqual([2, 2])
  })
})

describe('quickconnect password', () => {
  const field = () => document.querySelector<HTMLInputElement>('.password-field input')!
  const submit = async () => {
    await type(document.querySelector('.address-field input')!, 'demo.example.com')
    await type(field(), 'secret')
    await act(async () => button('Connect')!.click())
  }

  it('is cleared once connected', async () => {
    quickConnect = async () => ({ connection: { state: 'connected', site, secure: true }, remote: { path: '/', entries: [] }, localPath: null })
    await submit()
    expect(field().value).toBe('')
  })

  it('stays for another try when connecting failed', async () => {
    quickConnect = async () => {
      throw new Error('no route')
    }
    await submit()
    expect(field().value).toBe('secret')
  })
})
