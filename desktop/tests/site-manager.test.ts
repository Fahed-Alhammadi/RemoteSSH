// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { act, createElement } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { makeSite } from '../src/shared/site'
import type { SitesUpdate } from '../src/shared/types'
import { button, click, fakeApi, setupDom, type } from './helpers'

const fake = vi.hoisted(() => ({ current: null as unknown as ReturnType<typeof fakeApi>, fail: false }))
vi.mock('../src/api', async () => {
  const { fakeApi } = await import('./helpers')
  fake.current = fakeApi({
    saveSites: async (u: SitesUpdate) => {
      if (fake.fail) throw new Error('disk full')
      return { sites: u.sites, withPassword: ['A'], canStorePasswords: true }
    },
  })
  return { api: fake.current.api }
})

setupDom()
const { SiteManager } = await import('../src/components/SiteManager')
let root: Root
const closed = vi.fn()

beforeEach(async () => {
  fake.current.reset()
  fake.fail = false
  closed.mockReset()
  const host = document.createElement('div')
  document.body.append(host)
  root = createRoot(host)
  const site = makeSite({ id: 'A', name: 'Demo', host: 'demo.example.com', user: 'alex' })
  await act(async () =>
    root.render(
      createElement(SiteManager, {
        initial: { sites: [site], withPassword: ['A'], canStorePasswords: true },
        onClose: closed,
        onSaved: () => {},
        onConnect: () => {},
        onError: () => {},
      }),
    ),
  )
})
afterEach(async () => {
  await act(async () => root.unmount())
  document.body.replaceChildren()
})

const field = (id: string) => document.querySelector<HTMLInputElement>(`#${id}`)!
const saved = async () => {
  await click(button('Save'))
  return fake.current.calls('saveSites')[0][0] as SitesUpdate
}

describe('Site Manager', () => {
  it('lets a nested folder be typed, and saves it without outer slashes', async () => {
    await type(field('site-folder'), 'Work/')
    expect(field('site-folder').value).toBe('Work/')
    await type(field('site-folder'), '/Work/Prod/')
    expect((await saved()).sites[0].folder).toBe('Work/Prod')
  })

  it('takes no port above 65535', async () => {
    const port = document.querySelector<HTMLInputElement>('[aria-label=Port]')!
    await type(port, '6553')
    await type(port, '65536')
    expect(port.value).toBe('6553')
    await type(port, '65535')
    expect((await saved()).sites[0].port).toBe(65535)
  })

  it('keeps the saved password when something was typed and erased again', async () => {
    await type(field('site-password'), 'x')
    await type(field('site-password'), '')
    expect(field('site-password').placeholder).toContain('saved')
    expect((await saved()).passwords).toEqual({})
  })

  it('removes the saved password only when asked to', async () => {
    await click(button('Remove'))
    expect(field('site-password').placeholder).not.toContain('saved)')
    expect((await saved()).passwords).toEqual({ A: null })
  })

  it('says in the window why saving failed', async () => {
    fake.fail = true
    await saved()
    expect(document.querySelector('[role=alert]')?.textContent).toContain('disk full')
    expect(closed).not.toHaveBeenCalled()
  })
})
