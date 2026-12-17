// scripts/tauri-update-key.mjs: UPDATE_SIGNING_KEY (Ed25519 PEM) → Tauri's minisign key format.
// Tested with a throwaway key; the project's key never leaves keys/.
import { spawnSync } from 'node:child_process'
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

  it('refuses a key that does not match tauri.conf.json and prints no private key', () => {
    const { pem } = throwawayKey()
    const run = spawnSync(process.execPath, [SCRIPT], { input: pem, encoding: 'utf8' })
    expect(run.status).toBe(1)
    expect(run.stdout).toBe('')
    expect(run.stderr).toContain('does not match plugins.updater.pubkey')
  })

  it('refuses a key that is not Ed25519', async () => {
    const { tauriKeys } = await load()
    const { privateKey } = generateKeyPairSync('ec', { namedCurve: 'P-256' })
    expect(() => tauriKeys(privateKey.export({ type: 'pkcs8', format: 'pem' }).toString())).toThrow(/Ed25519/)
  })
})
