/// <reference types="vite/client" />

declare module 'virtual:licenses' {
  /** The text of the app's LICENSE file. */
  export const license: string
  /** Third-party code shipped in the app, sorted by name. */
  export const notices: { name: string; version: string; license: string; text: string }[]
  /** Rust crates built into the app, one entry per distinct license text. */
  export const crateNotices: { license: string; text: string; crates: { name: string; version: string }[] }[]
}
