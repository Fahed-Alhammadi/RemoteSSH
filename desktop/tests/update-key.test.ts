// scripts/tauri-update-key.mjs: UPDATE_SIGNING_KEY (Ed25519 PEM) → Tauri's minisign key format.
// Tested with a throwaway key; the project's key never leaves Keys/.
import { spawnSync } from 'node:child_process'
import { mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { generateKeyPairSync, scryptSync } from 'node:crypto'
import { dirname, join } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { describe, expect, it } from 'vitest'

const SCRIPT = join(dirname(fileURLToPath(import.meta.url)), '..', '..', 'scripts', 'tauri-update-key.mjs')

type KeyScript = {
  blake2b(data: Buffer, outlen: number): Buffer
  tauriKeys(pem: string): { privateKey: string; publicKey: string }
}
const load = async () => (await import(pathToFileURL(SCRIPT).href)) as KeyScript

/** The minisign text file inside Tauri's base64, as [comment, payload bytes]. */
function unwrap(tauri: string): [string, Buffer] {
  const [comment, payload] = Buffer.from(tauri, 'base64').toString('utf8').split('\n')
  return [comment, Buffer.from(payload, 'base64')]
}

function throwawayKey() {
  const { privateKey, publicKey } = generateKeyPairSync('ed25519')
  return {
    pem: privateKey.export({ type: 'pkcs8', format: 'pem' }).toString(),
    seed: Buffer.from(privateKey.export({ format: 'jwk' }).d!, 'base64url'),
    pk: Buffer.from(publicKey.export({ format: 'jwk' }).x!, 'base64url'),
  }
}

describe('tauri-update-key', () => {
  it('computes BLAKE2b-256 (RFC 7693 test vector)', async () => {
    const { blake2b } = await load()
    expect(blake2b(Buffer.from('abc'), 32).toString('hex')).toBe(
      'bddd813c634239723171ef3fee98579b94964e3bb1cb3e427262c8c068d52319',
    )
  })

  it('wraps the same Ed25519 key in a minisign public and secret key', async () => {
    const { tauriKeys, blake2b } = await load()
    const { pem, seed, pk } = throwawayKey()
    const keys = tauriKeys(pem)

    const [pubComment, pub] = unwrap(keys.publicKey)
    expect(pubComment).toMatch(/^untrusted comment: minisign public key: [0-9A-F]{16}$/)
    expect(pub.length).toBe(42)
    expect(pub.subarray(0, 2).toString()).toBe('Ed')
    expect(pub.subarray(10).equals(pk)).toBe(true)
    const keyId = pub.subarray(2, 10)

    const [secComment, sec] = unwrap(keys.privateKey)
    expect(secComment).toBe('untrusted comment: rsign encrypted secret key')
    expect(sec.length).toBe(158)
    expect(sec.subarray(0, 6).toString()).toBe('EdScB2')
    const salt = sec.subarray(6, 38)
    expect(sec.readBigUInt64LE(38)).toBe(1048576n) // opslimit
    expect(sec.readBigUInt64LE(46)).toBe(33554432n) // memlimit → N 2^15, r 8, p 1 in minisign
    // Decrypt with the empty password, as Tauri's signer does.
    const stream = scryptSync('', salt, 104, { N: 2 ** 15, r: 8, p: 1, maxmem: 64 * 1024 * 1024 })
    const plain = Buffer.from(sec.subarray(54).map((b, i) => b ^ stream[i]))
    expect(plain.subarray(0, 8).equals(keyId)).toBe(true)
    expect(plain.subarray(8, 40).equals(seed)).toBe(true)
    expect(plain.subarray(40, 72).equals(pk)).toBe(true)
    const chk = blake2b(Buffer.concat([Buffer.from('Ed'), keyId, plain.subarray(8, 72)]), 32)
    expect(plain.subarray(72).equals(chk)).toBe(true)

    // The public key (and its id) is the same every run.
    expect(tauriKeys(pem).publicKey).toBe(keys.publicKey)
  })

  /** Runs the script on a throwaway key, against a config holding `pubkey`. */
  function run(pem: string, pubkey: string, args: string[], env: Record<string, string> = {}) {
    const dir = mkdtempSync(join(tmpdir(), 'update-key-'))
    const config = join(dir, 'tauri.conf.json')
    writeFileSync(config, JSON.stringify({ plugins: { updater: { pubkey } } }))
    const environment: NodeJS.ProcessEnv = { ...process.env, TAURI_UPDATE_KEY_CONFIG: config, ...env }
    if (!env.GITHUB_ACTIONS) delete environment.GITHUB_ACTIONS
    const result = spawnSync(process.execPath, [SCRIPT, ...args.map((a) => a.replace('$DIR', dir))], {
      input: pem,
      encoding: 'utf8',
      env: environment,
    })
    return { ...result, dir }
  }

  it('needs --out and never writes the private key to stdout', async () => {
    const { tauriKeys } = await load()
    const { pem } = throwawayKey()
    const { publicKey } = tauriKeys(pem)
    const none = run(pem, publicKey, [])
    expect(none.status).toBe(2)
    expect(none.stdout).toBe('')
    rmSync(none.dir, { recursive: true })

    const ok = run(pem, publicKey, ['--out', '$DIR/key.txt'])
    expect(ok.status).toBe(0)
    expect(ok.stdout).toBe('')
    expect(ok.stderr).toContain(`Public key: ${publicKey}`)
    const written = readFileSync(join(ok.dir, 'key.txt'), 'utf8')
    expect(ok.stderr).not.toContain(written)
    expect(unwrap(written)[0]).toBe('untrusted comment: rsign encrypted secret key')
    rmSync(ok.dir, { recursive: true })
  })

  // Windows has no Unix permission bits (Node reports 0o666 for any writable file).
  it.skipIf(process.platform === 'win32')('narrows an existing --out file to mode 0600', async () => {
    const { tauriKeys } = await load()
    const { pem } = throwawayKey()
    const dir = mkdtempSync(join(tmpdir(), 'update-key-'))
    const file = join(dir, 'key.txt')
    writeFileSync(file, 'old', { mode: 0o644 })
    const r = run(pem, tauriKeys(pem).publicKey, ['--out', file])
    expect(r.status).toBe(0)
    expect(statSync(file).mode & 0o777).toBe(0o600)
    rmSync(dir, { recursive: true })
    rmSync(r.dir, { recursive: true })
  })

  it('masks the private key first in GitHub Actions', async () => {
    const { tauriKeys } = await load()
    const { pem } = throwawayKey()
    const r = run(pem, tauriKeys(pem).publicKey, ['--out', '$DIR/key.txt'], { GITHUB_ACTIONS: 'true' })
    expect(r.status).toBe(0)
    const key = readFileSync(join(r.dir, 'key.txt'), 'utf8')
    expect(r.stdout).toBe(`::add-mask::${key}\n`)
    rmSync(r.dir, { recursive: true })
  })

  it('refuses a key that does not match tauri.conf.json and writes no private key', () => {
    const { pem } = throwawayKey()
    const r = run(pem, 'some other key', ['--out', '$DIR/key.txt'])
    expect(r.status).toBe(1)
    expect(r.stdout).toBe('')
    expect(r.stderr).toContain('does not match plugins.updater.pubkey')
    expect(() => statSync(join(r.dir, 'key.txt'))).toThrow()
    rmSync(r.dir, { recursive: true })
  })

  it('refuses a key that does not match the committed tauri.conf.json', () => {
    const { pem } = throwawayKey()
    const dir = mkdtempSync(join(tmpdir(), 'update-key-'))
    const env: NodeJS.ProcessEnv = { ...process.env }
    delete env.TAURI_UPDATE_KEY_CONFIG
    delete env.GITHUB_ACTIONS
    const r = spawnSync(process.execPath, [SCRIPT, '--out', join(dir, 'key.txt')], { input: pem, encoding: 'utf8', env })
    expect(r.status).toBe(1)
    expect(r.stdout).toBe('')
    expect(() => statSync(join(dir, 'key.txt'))).toThrow()
    rmSync(dir, { recursive: true })
  })

  it('refuses a key that is not Ed25519', async () => {
    const { tauriKeys } = await load()
    const { privateKey } = generateKeyPairSync('ec', { namedCurve: 'P-256' })
    expect(() => tauriKeys(privateKey.export({ type: 'pkcs8', format: 'pem' }).toString())).toThrow(/Ed25519/)
  })
})
