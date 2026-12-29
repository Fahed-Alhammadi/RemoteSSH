import { useEffect, useMemo, useState } from 'react'
import type { TransferItem } from './shared/types'
import { api } from './api'
import { queueStats } from './listing'

/** The transfer queue as the main process reports it (snapshot at start, then coalesced updates). */
export function useQueue() {
  const [queue, setQueue] = useState<Map<string, TransferItem>>(new Map())
  const [processing, setProcessing] = useState(true)

  useEffect(() => {
    // Updates that arrive before the snapshot are newer than it.
    const gone = new Set<string>()
    let updated = false
    const off = api.onQueue((u) => {
      updated = true
      for (const id of u.removed) gone.add(id)
      setProcessing(u.processing)
      if (!u.upserts.length && !u.removed.length) return
      setQueue((q) => {
        const next = new Map(q)
        for (const id of u.removed) next.delete(id)
        for (const i of u.upserts) next.set(i.id, i)
        return next
      })
    })
    void api.queueSnapshot().then((u) => {
      const first = u.upserts.filter((i) => !gone.has(i.id)).map((i) => [i.id, i] as const)
      setQueue((q) => new Map([...first, ...q]))
      if (!updated) setProcessing(u.processing)
      gone.clear()
    })
    return off
  }, [])

  const items = useMemo(() => [...queue.values()], [queue])
  const stats = useMemo(() => queueStats(items), [items])
  return { items, processing, stats }
}
