// Makes the pictures of the README (docs/assets/) and of the website (Website/images/) from the screenshots in
// screenshots/linux/: the README header, feature pictures cut down to what they show, and the website WebP files.
// Needs Google Chrome and playwright-core, which the project does not install. Run it like this:
//   npm i --prefix /some/scratch/folder playwright-core
//   PLAYWRIGHT_CORE=/some/scratch/folder/ node scripts/readme-pictures.mjs
// Run it again after the screenshots change.
import { readFileSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { fileURLToPath, pathToFileURL } from 'node:url'

const from = process.env.PLAYWRIGHT_CORE ? pathToFileURL(process.env.PLAYWRIGHT_CORE.replace(/\/?$/, '/')).href : import.meta.url
const { chromium } = createRequire(from)('playwright-core')
const root = fileURLToPath(new URL('../', import.meta.url))
const url = (p) => pathToFileURL(root + p).href

const browser = await chromium.launch({ channel: 'chrome' })
const page = await browser.newPage({ viewport: { width: 1280, height: 560 }, deviceScaleFactor: 1.5 })
await page.goto(url('Website/privacy.html')) // a page of the project's own origin, so local files may be shown

const draw = async (html, file) => {
  await page.setContent(`<style>*{box-sizing:border-box;margin:0}body{background:transparent}</style>${html}`, { waitUntil: 'load' })
  await page.evaluate(() => Promise.all([document.fonts.ready, ...[...document.images].map((i) => i.decode())]))
  await page.locator('#c').screenshot({ path: root + 'docs/assets/' + file, omitBackground: true })
}

// The header: one idea, a file handed over from your computer to your server, as in the app icon
// ("Quiet handoff"). Workbench colours: brand ink, accent blue, light accent. Fonts: IBM Plex from the website.
await draw(`<style>
@font-face{font-family:Cond;src:url(${url('Website/fonts/plex-sans-condensed-600.woff2')});font-weight:600}
@font-face{font-family:Plex;src:url(${url('Website/fonts/plex-sans-400.woff2')});font-weight:400}
@font-face{font-family:Plex;src:url(${url('Website/fonts/plex-sans-500.woff2')});font-weight:500}
@font-face{font-family:Mono;src:url(${url('Website/fonts/plex-mono-400.woff2')})}
#c{position:relative;width:1280px;height:560px;background:#0e1117;border-radius:22px;overflow:hidden;font-family:Plex;color:#e5e8ee;-webkit-font-smoothing:antialiased}
.b{position:absolute;left:64px;top:50px;display:flex;align-items:center;gap:14px;font-family:Cond;font-weight:600;font-size:30px}
.b img{width:46px;height:46px;border-radius:11px}
.hand{position:absolute;left:64px;top:140px;display:flex;align-items:center;gap:0}
.side{width:168px;height:96px;border-radius:12px;border:1.5px solid #3a4352;background:#151a22;padding:14px 16px;display:flex;flex-direction:column;justify-content:space-between}
.side.r{border-color:#2f5fd0;background:#132042}
.side small{font-size:13px;color:#97a1b0;font-weight:500}.side.r small{color:#8ab4ff}
.side span{font-family:Mono;font-size:13px;color:#e5e8ee;background:#ffffff10;border-radius:6px;padding:4px 8px;align-self:flex-start}
.side.r span{background:#8ab4ff22}
.gap{width:120px;height:96px;position:relative}
.gap svg{position:absolute;inset:0}
.p{position:absolute;left:64px;top:250px;font-family:Mono;font-size:13.5px;color:#97a1b0}
.w{position:absolute;left:64px;top:296px;display:grid;gap:12px}
.w strong{font-family:Cond;font-weight:600;font-size:46px;line-height:48px;letter-spacing:-.01em}
.w strong i{font-style:normal;color:#8ab4ff}
.w p{font-size:16.5px;color:#97a1b0;margin-top:2px}
.s{position:absolute;left:650px;top:92px;width:1000px;border-radius:14px;border:1px solid #2a313c}
</style>
<div id="c">
<div class="b"><img src="${url('assets/icon.png')}" alt="">RemoteSSH</div>
<div class="hand">
  <div class="side"><small>Your computer</small><span>careers.html</span></div>
  <div class="gap"><svg viewBox="0 0 120 96" fill="none" stroke-linecap="round" stroke-linejoin="round">
    <path d="M8 48H104" stroke="#3a4352" stroke-width="2" stroke-dasharray="2 8"/>
    <path d="M50 34L64 48L50 62" stroke="#8ab4ff" stroke-width="5"/></svg></div>
  <div class="side r"><small>Your server</small><span>careers.html</span></div>
</div>
<div class="p">SFTP · FTP · FTPS&nbsp;&nbsp;on macOS, Windows and Linux</div>
<div class="w">
  <div><strong>Both sides<i>.</i></strong><p>Your folder and the server's, side by side</p></div>
  <div><strong>Every file moved<i>.</i></strong><p>A queue that retries and resumes</p></div>
  <div><strong>A shell there<i>.</i></strong><p>Opens in the folder you are looking at</p></div>
</div>
<img class="s" src="${url('screenshots/linux/terminal-dark.png')}" alt=""></div>`, 'header.png')

// Feature pictures. The Linux screenshots are 1280 x 800 CSS pixels at 2x; the sites sidebar takes the first 223.
// [screenshot, picture, left, top, width, height]: the part worth showing, in CSS pixels.
for (const [shot, file, left, top, width, height] of [
  ['app-light', 'both-sides', 223, 44, 1057, 452],
  ['terminal-light', 'terminal', 230, 555, 1040, 222],
]) {
  await draw(`<div id="c" style="width:${width}px;height:${height}px;overflow:hidden;border-radius:14px;position:relative;background:#fff">
    <img src="${url(`screenshots/linux/${shot}.png`)}" style="position:absolute;width:1280px;left:-${left}px;top:-${top}px"></div>`, file + '.png')
}
// Dialogs are already cut; only round them.
for (const [shot, file, width] of [['certificate-light', 'certificate', 600], ['settings-updates-light', 'updates', 520]]) {
  await draw(`<div id="c" style="width:${width}px;display:inline-block;border-radius:14px;overflow:hidden;line-height:0">
    <img src="${url(`screenshots/linux/${shot}.png`)}" style="width:${width}px"></div>`, file + '.png')
}
// The website's pictures (Website/images/), from the same screenshots: WebP in three widths for the srcset, and the
// social preview (og-image.jpg: the light window, 1200 wide, top 630 px). Encoded by Chrome, so no cwebp is needed.
const encode = async (shot, file, width, height, type, quality, top = 0) => {
  const data = await page.evaluate(async ({ src, width, height, type, quality, top }) => {
    const img = new Image(); img.src = src; await img.decode()
    const scale = width / img.naturalWidth, h = height ?? Math.round(img.naturalHeight * scale)
    const c = document.createElement('canvas'); c.width = width; c.height = h
    const g = c.getContext('2d'); g.imageSmoothingQuality = 'high'
    g.drawImage(img, 0, -top * scale, width, img.naturalHeight * scale)
    return c.toDataURL(type, quality).split(',')[1]
  }, { src: 'data:image/png;base64,' + readFileSync(root + `screenshots/linux/${shot}.png`).toString('base64'), width, height, type, quality, top })
  writeFileSync(root + 'Website/images/' + file, Buffer.from(data, 'base64'))
}
for (const name of ['app-light', 'app-dark', 'terminal-light', 'terminal-dark']) {
  await encode(name, `${name}.webp`, 2560, null, 'image/webp', 0.8)
  await encode(name, `${name}-1920.webp`, 1920, null, 'image/webp', 0.8)
  await encode(name, `${name}-1280.webp`, 1280, null, 'image/webp', 0.8)
}
for (const name of ['certificate-light', 'certificate-dark']) await encode(name, `${name}.webp`, 1200, null, 'image/webp', 0.85)
await encode('app-light', 'og-image.jpg', 1200, 630, 'image/jpeg', 0.86)
await browser.close()
