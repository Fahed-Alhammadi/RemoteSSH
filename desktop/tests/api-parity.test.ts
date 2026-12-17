import { readFileSync } from 'node:fs'
import { describe, expect, it } from 'vitest'
import { invokeMethods } from '../src/shared/api'

describe('Tauri command list', () => {
  it('registers exactly the commands the renderer invokes', () => {
    const source = readFileSync(new URL('../src-tauri/src/commands.rs', import.meta.url), 'utf8')
    const body = /pub const COMMANDS: &\[&str\] = &\[([^\]]*)\]/.exec(source)?.[1] ?? ''
    const rustCommands = [...body.matchAll(/"([A-Za-z]+)"/g)].map((m) => m[1])
    expect(rustCommands).toHaveLength(new Set(rustCommands).size)
    expect(new Set(rustCommands)).toEqual(new Set(invokeMethods))
  })
})
