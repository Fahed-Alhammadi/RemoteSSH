// Text on its background in styles.css meets WCAG AA (4.5:1), in both themes.
import { readFileSync } from 'node:fs'
import { expect, it } from 'vitest'

const css = readFileSync(new URL('../src/styles.css', import.meta.url), 'utf8')
const tokens = (block: string) => Object.fromEntries([...block.matchAll(/--([\w-]+):\s*([^;]+);/g)].map((m) => [m[1], m[2].trim()]))
const root = /:root \{([\s\S]*?)\n\}/.exec(css)![1]
const dark = /@media \(prefers-color-scheme: dark\) \{\s*:root \{([\s\S]*?)\n {2}\}/.exec(css)![1]

type RGB = [number, number, number]
function color(value: string, under: RGB): RGB {
  const hex = /^#(..)(..)(..)$/.exec(value)
  if (hex) return hex.slice(1).map((h) => parseInt(h, 16)) as RGB
  const [r, g, b, a = 1] = value.match(/[\d.]+/g)!.map(Number)
  return [r, g, b].map((c, i) => c * a + under[i] * (1 - a)) as RGB
}
const luminance = (c: RGB) => {
  const [r, g, b] = c.map((v) => ((v /= 255) <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4))
  return 0.2126 * r + 0.7152 * g + 0.0722 * b
}
const ratio = (a: RGB, b: RGB) => {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x)
  return (hi + 0.05) / (lo + 0.05)
}

it.each([['light', tokens(root)], ['dark', { ...tokens(root), ...tokens(dark) }]])('%s theme', (_, t) => {
  const canvas = color(t.canvas, [0, 0, 0])
  const low: string[] = []
  const check = (text: string, ...layers: string[]) => {
    const bg = layers.reduce((under, l) => color(t[l], under), canvas)
    const r = ratio(color(t[text], bg), bg)
    if (r < 4.5) low.push(`${text} on ${layers.join(' + ')}: ${r.toFixed(2)}`)
  }
  for (const fill of ['accent', 'accent-top', 'accent-hover']) check('on-accent', fill)
  check('on-danger', 'c-red')
  for (const panel of ['surface', 'sidebar', 'chrome', 'elevated']) {
    for (const text of ['text', 'muted', 'accent-text', 'c-red']) check(text, panel)
    check('muted', panel, 'surface-2')
    check('muted', panel, 'hover')
    check('muted', panel, 'field-bg')
    check('accent-text', panel, 'accent-soft')
  }
  for (const text of ['c-blue', 'c-green', 'c-red']) check(text, 'chrome', 'surface') // activity log
  for (const text of ['text', 'accent-text', 'muted']) check(text, 'surface', 'selection')
  expect(low).toEqual([])
})
