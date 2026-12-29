// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { act, createElement } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { makeSite } from '../src/shared/site'
import { button, click, setupDom, type } from './helpers'

vi.mock('../src/api', () => ({ api: { platform: 'linux' } }))
setupDom()
const { initials, Sidebar } = await import('../src/components/Sidebar')
const { ContextMenu } = await import('../src/components/ui')

const sites = [
  makeSite({ id: 'A', name: 'Demo shop', host: 'shop.example.com', user: 'alex' }),
  makeSite({ id: 'B', name: 'Blog', host: 'blog.example.org', user: 'web', folder: 'Clients' }),
  makeSite({ id: 'C', name: 'Backup', host: 'nas.example.org', user: 'root', folder: 'Home' }),
]
let root: Root
const onCollapse = vi.fn()
const onTheme = vi.fn()
const render = (collapsed = false) =>
  act(async () =>
    root.render(
      createElement(Sidebar, {
        sites, collapsed, onCollapse, theme: 'system', onTheme,
        connection: { state: 'disconnected', site: null, secure: false },
        onConnect: () => {}, onManage: () => {}, onSettings: () => {},
      }),
    ),
  )
beforeEach(async () => {
  onCollapse.mockReset()
  onTheme.mockReset()
  const host = document.createElement('div')
  document.body.append(host)
  root = createRoot(host)
  await render()
})
afterEach(async () => {
  await act(async () => root.unmount())
  document.body.replaceChildren()
})
const shown = () => [...document.querySelectorAll('.site-item')].map((b) => b.querySelector('.site-name')?.textContent ?? b.getAttribute('aria-label'))
const search = () => document.querySelector('[aria-label="Search saved sites"]')!

describe('sidebar', () => {
  it('finds sites by name, host, user or folder', async () => {
    for (const [query, names] of [['SHOP', ['Demo shop']], ['example.org', ['Blog', 'Backup']], ['root', ['Backup']], ['clients', ['Blog']]] as const) {
      await type(search(), query)
      expect(shown()).toEqual(names)
    }
    await type(search(), 'zzz')
    expect(document.body.textContent).toContain('No site matches “zzz”')
  })

  it('shows every site by its initials and full name when collapsed, whatever was searched', async () => {
    await type(search(), 'blog')
    await click(button('Collapse sidebar'))
    expect(onCollapse).toHaveBeenCalledWith(true)
    await render(true)
    expect(shown()).toEqual(['Demo shop', 'Blog', 'Backup'])
    expect([...document.querySelectorAll('.site-item .squircle')].map((s) => s.textContent)).toEqual(['DS', 'BL', 'BA'])
  })

  it('makes initials of any name', () => {
    expect(['web-01', 'a', '日本 語', '  ', '🚀 rocket'].map(initials)).toEqual(['W0', 'A', '日語', '?', '🚀R'])
  })

  it('switches between the system theme, light and dark', async () => {
    expect(document.querySelector('.theme-dock [aria-checked=true]')?.textContent?.trim()).toBe('System')
    await click(button('Dark'))
    expect(onTheme).toHaveBeenCalledWith('dark')
  })
})

it('a menu is drawn above everything, not inside the panel that opened it', async () => {
  // The panels clip, and those with a blur would also move a fixed menu.
  await act(async () => root.render(createElement('section', { id: 'panel' }, createElement(ContextMenu, { x: 5, y: 5, items: [{ label: 'Copy', onClick: () => {} }], onClose: () => {} }))))
  expect(document.querySelector('[role=menu]')).not.toBeNull()
  expect(document.querySelector('#panel [role=menu]')).toBeNull()
})
