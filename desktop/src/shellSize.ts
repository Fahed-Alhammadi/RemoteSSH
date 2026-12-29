const DELAY = 60

/**
 * Tells a shell the size of its terminal. The size can change while the shell is still starting (the dock springs
 * open, a slow login), so the last size is kept and sent once there is a shell; and a drag or a spring changes it on
 * every frame, so only the size it settles on is sent.
 */
export class ShellSize {
  private id: number | null = null
  private sent = ''
  private latest: [cols: number, rows: number] | null = null
  private timer: ReturnType<typeof setTimeout> | undefined

  constructor(private send: (id: number, cols: number, rows: number) => void) {}

  /** A shell has started with this size. */
  opened(id: number, cols: number, rows: number) {
    this.id = id
    this.sent = `${cols}x${rows}`
    this.schedule()
  }

  changed(cols: number, rows: number) {
    this.latest = [cols, rows]
    this.schedule()
  }

  closed() {
    this.id = null
    clearTimeout(this.timer)
  }

  private schedule() {
    clearTimeout(this.timer)
    this.timer = setTimeout(() => {
      if (this.id == null || !this.latest) return
      const [cols, rows] = this.latest
      if (this.sent === `${cols}x${rows}`) return
      this.sent = `${cols}x${rows}`
      this.send(this.id, cols, rows)
    }, DELAY)
  }
}
