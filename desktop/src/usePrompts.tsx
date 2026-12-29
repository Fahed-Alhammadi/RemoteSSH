import { useCallback, useEffect, useState } from 'react'
import type { LucideIcon } from 'lucide-react'
import type { PromptRequest } from './shared/types'
import { api } from './api'
import { PromptDialog } from './components/Prompts'

interface PendingPrompt {
  key: number
  /** The core's id of a question it asked. */
  id?: number
  request: PromptRequest
  /** Dialog icon for prompts the window asks itself (the default depends on the kind). */
  icon?: LucideIcon
  resolve: (value: unknown) => void
  answered?: boolean
}

let promptKey = 0

/**
 * One queue for every question: those the main process sends (host keys, passwords, overwrite…) and those the window
 * asks itself (`ask`). They are shown one at a time, oldest first.
 */
export function usePrompts() {
  const [prompts, setPrompts] = useState<PendingPrompt[]>([])

  const ask = useCallback(
    <T,>(request: PromptRequest, icon?: LucideIcon) =>
      new Promise<T>((resolve) => setPrompts((p) => [...p, { key: ++promptKey, request, icon, resolve: resolve as (v: unknown) => void }])),
    [],
  )

  useEffect(
    () =>
      api.onPrompt(({ id, request }) =>
        setPrompts((p) => [...p, { key: ++promptKey, id, request, resolve: (v) => void api.answerPrompt(id, v) }]),
      ),
    [],
  )
  useEffect(() => api.onPromptDismiss((id) => setPrompts((p) => p.filter((x) => x.id !== id))), [])

  const prompt = prompts[0]
  const dialog = prompt && (
    <PromptDialog
      key={prompt.key}
      request={prompt.request}
      icon={prompt.icon}
      done={(value) => {
        // Answered once and removed by key, so a second answer (double click, Enter + click) cannot
        // reach the server twice or drop the next question.
        if (prompt.answered) return
        prompt.answered = true
        prompt.resolve(value)
        setPrompts((p) => p.filter((x) => x.key !== prompt.key))
      }}
    />
  )

  return { ask, dialog }
}
