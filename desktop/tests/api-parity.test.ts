import { readFileSync } from 'node:fs'
import { describe, expect, it } from 'vitest'
import { invokeMethods } from '../src/shared/api'

const read = (path: string) => readFileSync(new URL(path, import.meta.url), 'utf8')

describe('Tauri command list', () => {
  it('registers exactly the commands the renderer invokes', () => {
    const body = /list_commands! \{([^}]*)\}/.exec(read('../src-tauri/src/commands.rs'))?.[1]
    expect(body, 'list_commands! { ... } not found in commands.rs').toBeDefined()
    const rustCommands = body!.split(',').map((n) => n.trim()).filter(Boolean)
    expect(rustCommands).toHaveLength(new Set(rustCommands).size)
    expect(new Set(rustCommands)).toEqual(new Set(invokeMethods))
  })

  it('sends only camelCase argument keys, one invoke per method', () => {
    const calls = [...read('../src/api.ts').matchAll(/invoke\('(\w+)'(?:, \{([^}]*)\})?\)/g)]
    expect(new Set(calls.map((c) => c[1]))).toEqual(new Set(invokeMethods))
    for (const [, , args = ''] of calls) {
      for (const part of args.split(',').map((p) => p.trim()).filter(Boolean)) {
        const key = part.split(':')[0].trim()
        expect(key, part).toMatch(/^[a-z][A-Za-z0-9]*$/)
        expect(key, part).not.toMatch(/[A-Z]{2}/)
      }
    }
  })
})
