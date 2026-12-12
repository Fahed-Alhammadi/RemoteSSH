import { useEffect, useMemo, useState } from 'react'
import type { TransferItem } from '../shared/types'
import { api } from './api'
import { queueStats } from './listing'

/** The transfer queue as the main process reports it (snapshot at start, then coalesced updates). */
export function useQueue() {
  const [queue, setQueue] = useState<Map<string, TransferItem>>(new Map())
  const [processing, setProcessing] = useState(true)

  useEffect(() => {
    void api.queueSnapshot().then((u) => {
      setQueue(new Map(u.upserts.map((i) => [i.id, i])))
      setProcessing(u.processing)
    })
    return api.onQueue((u) => {
      setProcessing(u.processing)
      if (!u.upserts.length && !u.removed.length) return
      setQueue((q) => {
        const next = new Map(q)
        for (const id of u.removed) next.delete(id)
        for (const i of u.upserts) next.set(i.id, i)
        return next
      })
    })
  }, [])

  const items = useMemo(() => [...queue.values()], [queue])
  const stats = useMemo(() => queueStats(items), [items])
  return { items, processing, stats }
}
