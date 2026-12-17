import { useEffect, useRef, useState, type ReactNode } from 'react'
import type { LucideIcon } from 'lucide-react'
import { ArrowLeft, ArrowUpRight, BookOpen, ChevronRight, Code, Globe, Hand, Library, Megaphone, MessageSquare, Scale } from 'lucide-react'
import { getVersion } from '@tauri-apps/api/app'
import { Modal } from './ui'

const repository = 'https://github.com/Fahed-Alhammadi/RemoteSSH'
const website = 'https://fahed-alhammadi.github.io/RemoteSSH/'

type Page = 'about' | 'license' | 'notices'

type Licenses = typeof import('virtual:licenses')

/** The bundled license texts (about 400 kB), loaded from their own chunk when About opens; 'failed' if it can't be. */
function useLicenses(): Licenses | 'failed' | null {
  const [licenses, setLicenses] = useState<Licenses | 'failed' | null>(null)
  useEffect(() => {
    let live = true
    import('virtual:licenses').then(
      (m) => live && setLicenses(m),
      (err: unknown) => {
        console.error('Could not load the license texts:', err)
        if (live) setLicenses('failed')
      },
    )
    return () => {
      live = false
    }
  }, [])
  return licenses
}

/** The running app's version (tauri.conf.json, set from the release tag), or null until (or unless) it is known. */
function useVersion(): string | null {
  const [version, setVersion] = useState<string | null>(null)
  useEffect(() => {
    let live = true
    getVersion().then(
      (v) => live && setVersion(v),
      (err: unknown) => console.error('Could not read the app version:', err),
    )
    return () => {
      live = false
    }
  }, [])
  return version
}

/** About RemoteSSH: brand panel, then Support, Project and Legal, then the copyright (global About design, 2026-12-14). */
export function AboutDialog({ onClose }: { onClose: () => void }) {
  const [page, setPage] = useState<Page>('about')
  const version = useVersion()
  const licenses = useLicenses()
  const title = page === 'license' ? 'Software license' : page === 'notices' ? 'Third-party licenses' : 'About RemoteSSH'
  return (
    <Modal title={title} onClose={onClose} width={460}>
      {page === 'about' ? (
        <div className="about">
          <BrandPanel version={version} />
          <Section title="Support">
            <Row icon={BookOpen} title="Help and documentation" href={`${repository}#readme`} />
            <Row icon={MessageSquare} title="Send feedback" href={`${repository}/issues`} />
          </Section>
          <Section title="Project">
            <Row icon={Globe} title="Official website" href={website} />
            <Row icon={Code} title="Source code" href={repository} />
            {version && <Row icon={Megaphone} title="What's new" href={`${repository}/releases/tag/v${version}`} />}
          </Section>
          <Section title="Legal">
            <Row icon={Hand} title="Privacy policy" href={`${website}privacy.html`} />
            <Row icon={Scale} title="Software license" detail="MIT" onClick={() => setPage('license')} />
            <Row icon={Library} title="Third-party licenses" onClick={() => setPage('notices')} />
          </Section>
          <p className="about-footer">© 2026 Fahed Alhammadi</p>
        </div>
      ) : (
        <div className="about-text">
          <button type="button" className="about-back" onClick={() => setPage('about')} autoFocus>
            <ArrowLeft size={16} aria-hidden /> About RemoteSSH
          </button>
          {!licenses ? null : licenses === 'failed' ? (
            <p className="muted">Could not load the license texts.</p>
          ) : page === 'license' ? (
            <LicenseText text={licenses.license} />
          ) : (
            <>
              <p className="muted">RemoteSSH includes the following open-source software.</p>
              {licenses.notices.map((n) => (
                <section key={n.name}>
                  <h3>
                    {n.name} <span className="muted">{n.version} · {n.license}</span>
                  </h3>
                  <LicenseText text={n.text} />
                </section>
              ))}
              {/* Rust crates share license texts, so each text is shown once with the crates it covers. */}
              {licenses.crateNotices.map((n, i) => (
                <section key={i}>
                  <h3>
                    {n.crates.map((c) => c.name).join(', ')} <span className="muted">{n.license}</span>
                  </h3>
                  <p className="muted">{n.crates.map((c) => `${c.name} ${c.version}`).join(', ')}</p>
                  <LicenseText text={n.text} />
                </section>
              ))}
            </>
          )}
        </div>
      )}
    </Modal>
  )
}

function BrandPanel({ version }: { version: string | null }) {
  const [copied, setCopied] = useState(false)
  const timer = useRef<number | undefined>(undefined)
  useEffect(() => () => window.clearTimeout(timer.current), [])
  const copy = () => {
    if (!version) return
    void navigator.clipboard.writeText(version).then(() => {
      setCopied(true)
      window.clearTimeout(timer.current)
      timer.current = window.setTimeout(() => setCopied(false), 1600)
    })
  }
  return (
    <div className="about-brand">
      {/* The icon's handoff chevron as a faint motif, clipped to the panel. */}
      <svg className="about-motif" viewBox="0 0 100 100" aria-hidden>
        <path d="M30 18 62 50 30 82" />
        <path d="M58 4 104 50 58 96" />
      </svg>
      <img src="./icon.png" alt="" width={72} height={72} />
      <h3>RemoteSSH</h3>
      <p className="about-tagline">SFTP, FTP and FTPS file transfer</p>
      {version && (
        <button type="button" className="about-version" onClick={copy} title="Copy version">
          {copied ? 'Copied' : `Version ${version}`}
        </button>
      )}
      <span className="visually-hidden" aria-live="polite">{copied ? 'Version copied' : ''}</span>
      <p className="about-credit">Developed by Fahed Alhammadi</p>
    </div>
  )
}

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="about-section" aria-label={title}>
      <h4>{title}</h4>
      <div className="about-rows">{children}</div>
    </section>
  )
}

function Row(props: { icon: LucideIcon; title: string; detail?: string; href?: string; onClick?: () => void }) {
  const { icon: Icon, title, detail, href, onClick } = props
  const content = (
    <>
      <Icon size={16} className="about-row-icon" aria-hidden />
      <span className="about-row-title">{title}</span>
      {detail && <span className="about-row-detail">{detail}</span>}
      {href ? <ArrowUpRight size={15} className="about-row-end" aria-label="(opens in browser)" /> : <ChevronRight size={15} className="about-row-end" aria-hidden />}
    </>
  )
  return href ? (
    <a className="about-row" href={href} target="_blank" rel="noreferrer">{content}</a>
  ) : (
    <button type="button" className="about-row" onClick={onClick}>{content}</button>
  )
}

/** License text with its hard line breaks joined, so it wraps to the dialog; blank lines stay paragraph breaks. */
function LicenseText({ text }: { text: string }) {
  const paragraphs = text.split(/\n\s*\n/).map((p) => p.trim().replace(/\s*\n\s*/g, ' ')).filter(Boolean)
  return (
    <div className="about-license">
      {paragraphs.map((p, i) => <p key={i}>{p}</p>)}
    </div>
  )
}
