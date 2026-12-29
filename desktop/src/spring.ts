/**
 * Small spring and gesture helpers, after Apple's "Designing Fluid Interfaces" (WWDC 2018).
 * Springs are described by a damping ratio (1 = no overshoot) and a response in seconds, not a duration,
 * and start from the value on screen with the velocity the gesture had, so they can be interrupted and
 * redirected at any moment.
 */

export interface SpringOptions {
  /** 1 settles without overshoot; below 1 bounces. Default 1. */
  damping?: number
  /** Roughly how long it takes to get there, in seconds. Default 0.35. */
  response?: number
  /** Starting velocity in units per second (a released pointer's speed). Default 0. */
  velocity?: number
}

export const reducedMotion = () => window.matchMedia('(prefers-reduced-motion: reduce)').matches

/** Animates `from` → `to`, calling `onFrame` every display frame. Returns a function that stops it where it is. */
export function springTo(from: number, to: number, opts: SpringOptions, onFrame: (value: number) => void, onDone?: () => void): () => void {
  const { damping = 1, response = 0.35 } = opts
  let x = from
  let v = opts.velocity ?? 0
  let frame = 0
  let last = 0
  // Apple's parameters → a unit-mass spring.
  const stiffness = (2 * Math.PI / response) ** 2
  const friction = (4 * Math.PI * damping) / response
  const finish = () => {
    onFrame(to)
    onDone?.()
  }
  if (reducedMotion()) {
    frame = requestAnimationFrame(finish)
    return () => cancelAnimationFrame(frame)
  }
  const step = (now: number) => {
    let dt = last ? Math.min(0.25, (now - last) / 1000) : 1 / 60
    last = now
    // The real time between frames (up to a stall), so slow drawing skips ahead instead of playing in slow motion.
    // Fixed small sub-steps keep stiff springs stable whatever the frame rate.
    while (dt > 0) {
      const h = Math.min(dt, 1 / 240)
      v += (-stiffness * (x - to) - friction * v) * h
      x += v * h
      dt -= h
    }
    if (Math.abs(x - to) < 0.5 && Math.abs(v) < 10) return finish()
    onFrame(x)
    frame = requestAnimationFrame(step)
  }
  frame = requestAnimationFrame(step)
  return () => cancelAnimationFrame(frame)
}

/** Where a released gesture would come to rest, the way a scroll view decelerates (Apple's projection). */
export function project(velocity: number, decelerationRate = 0.998): number {
  return ((velocity / 1000) * decelerationRate) / (1 - decelerationRate)
}

/** Soft limit: the further past a bound, the less the element follows. */
export function rubberband(overshoot: number, dimension: number, constant = 0.55): number {
  return (overshoot * dimension * constant) / (dimension + constant * Math.abs(overshoot))
}

/** Keeps the last few pointer samples so the release velocity is known. */
export class VelocityTracker {
  private samples: { t: number; v: number }[] = []
  add(value: number, t = performance.now()) {
    this.samples.push({ t, v: value })
    while (this.samples.length > 2 && t - this.samples[0].t > 100) this.samples.shift()
  }
  /** Units per second over the last ~100 ms; 0 when the pointer had stopped before release. */
  velocity(now = performance.now()): number {
    const s = this.samples
    if (s.length < 2 || now - s[s.length - 1].t > 80) return 0
    const a = s[0]
    const b = s[s.length - 1]
    return b.t > a.t ? ((b.v - a.v) / (b.t - a.t)) * 1000 : 0
  }
}
