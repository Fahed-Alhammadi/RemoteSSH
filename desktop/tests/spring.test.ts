import { describe, expect, it, vi } from 'vitest'
import { project, rubberband, springTo, VelocityTracker } from '../src/spring'

describe('gesture math', () => {
  it('projects a flick the way Apple does (exponential deceleration)', () => {
    expect(project(0)).toBe(0)
    expect(project(1000)).toBeCloseTo(499, 0)
    expect(project(-1000)).toBeCloseTo(-499, 0)
    // A snappier rate travels less far.
    expect(Math.abs(project(1000, 0.99))).toBeLessThan(project(1000))
  })

  it('rubber-bands: follows less the further past the bound, never reaches the dimension', () => {
    const d = 800
    expect(rubberband(0, d)).toBe(0)
    expect(rubberband(100, d)).toBeLessThan(100)
    expect(rubberband(200, d) - rubberband(100, d)).toBeLessThan(rubberband(100, d))
    expect(rubberband(1e9, d)).toBeLessThan(d)
    expect(rubberband(-100, d)).toBeCloseTo(-rubberband(100, d))
  })

  it('measures release velocity over the last samples, and 0 after a pause', () => {
    const t = new VelocityTracker()
    t.add(0, 0)
    t.add(10, 16)
    t.add(20, 32)
    expect(t.velocity(40)).toBeCloseTo(625)
    expect(t.velocity(200)).toBe(0)
  })
})

describe('slow drawing', () => {
  it('takes no longer when every frame takes a fifth of a second', () => {
    vi.stubGlobal('window', { matchMedia: () => ({ matches: false }) })
    let next: ((now: number) => void) | null = null
    vi.stubGlobal('requestAnimationFrame', (f: (now: number) => void) => ((next = f), 1))
    let done = false
    let highest = 0
    springTo(0, 200, {}, (v) => (highest = Math.max(highest, v)), () => (done = true))
    let now = 1000
    for (; !done && now < 9000; now += 200) next!(now)
    vi.unstubAllGlobals()
    expect(now - 1000).toBeLessThanOrEqual(1000)
    expect(highest).toBeLessThanOrEqual(200.5)
  })
})
