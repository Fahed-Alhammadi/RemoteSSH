// Makes the pictures of the README (docs/assets/) and of the website (Website/images/) from the screenshots in
// screenshots/linux/: the README header, feature pictures cut down to what they show, and the website WebP files.
// Needs Google Chrome and playwright-core, which the project does not install. Run it like this:
//   npm i --prefix /some/scratch/folder playwright-core
//   PLAYWRIGHT_CORE=/some/scratch/folder/ node scripts/readme-pictures.mjs
// Run it again after the screenshots change.
import { readFileSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { crc32, deflateSync } from 'node:zlib'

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
  await save(await page.locator('#c').screenshot({ omitBackground: true }), root + 'docs/assets/' + file)
}
// Rounds each colour to an even value, which nobody can see and which makes the soft backgrounds much smaller as PNG.
// With `cut` [left, top, width, height, corner radius] only that part is kept, `width` pixels wide.
const save = async (png, path, cut) => {
  const data = await page.evaluate(async ({ src, cut }) => {
    const img = new Image(); img.src = src; await img.decode()
    const [left, top, width, height, radius] = cut ?? [0, 0, img.naturalWidth, img.naturalHeight, 0]
    const c = document.createElement('canvas'); c.width = width; c.height = height
    const g = c.getContext('2d')
    if (radius) { g.roundRect(0, 0, width, height, radius); g.clip() }
    g.drawImage(img, -left, -top)
    const d = g.getImageData(0, 0, width, height)
    for (let i = 0; i < d.data.length; i++) if (i % 4 !== 3) d.data[i] &= 254
    let raw = ''
    for (let i = 0; i < d.data.length; i += 32768) raw += String.fromCharCode(...d.data.subarray(i, i + 32768))
    return { width, height, raw: btoa(raw) }
  }, { src: 'data:image/png;base64,' + png.toString('base64'), cut })
  writeFileSync(path, encodePng(data.width, data.height, Buffer.from(data.raw, 'base64')))
}
// Packs RGBA pixels tighter than Chrome does: the best of three filters for each row, then the strongest deflate.
const encodePng = (width, height, pixels) => {
  const stride = width * 4, rows = []
  for (let y = 0; y < height; y++) {
    const at = (x, line) => (x < 0 || line < 0 ? 0 : pixels[line * stride + x])
    let best = null
    for (const filter of [1, 2, 4]) {
      const row = Buffer.alloc(stride + 1); row[0] = filter
      let sum = 0
      for (let x = 0; x < stride; x++) {
        const a = at(x - 4, y), b = at(x, y - 1), c = x < 4 ? 0 : at(x - 4, y - 1), p = a + b - c
        const paeth = Math.abs(p - a) <= Math.abs(p - b) && Math.abs(p - a) <= Math.abs(p - c) ? a : Math.abs(p - b) <= Math.abs(p - c) ? b : c
        row[x + 1] = pixels[y * stride + x] - (filter === 1 ? a : filter === 2 ? b : paeth)
        sum += row[x + 1] < 128 ? row[x + 1] : 256 - row[x + 1]
      }
      if (!best || sum < best.sum) best = { row, sum }
    }
    rows.push(best.row)
  }
  const chunk = (type, data) => {
    const body = Buffer.concat([Buffer.from(type), data]), out = Buffer.alloc(body.length + 8)
    out.writeUInt32BE(data.length); body.copy(out, 4); out.writeUInt32BE(crc32(body), body.length + 4)
    return out
  }
  const head = Buffer.alloc(13); head.writeUInt32BE(width); head.writeUInt32BE(height, 4); head.set([8, 6], 8)
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', head), chunk('IDAT', deflateSync(Buffer.concat(rows), { level: 9, memLevel: 9 })), chunk('IEND', Buffer.alloc(0))])
}

// The header: one idea, a file handed over from your computer to your server, as in the app icon
// ("Quiet handoff"). Colours: brand ink, accent blue, light accent. Fonts: IBM Plex from the website.
await draw(`<style>
@font-face{font-family:Cond;src:url(${url('Website/fonts/plex-sans-condensed-600.woff2')});font-weight:600}
@font-face{font-family:Plex;src:url(${url('Website/fonts/plex-sans-400.woff2')});font-weight:400}
@font-face{font-family:Plex;src:url(${url('Website/fonts/plex-sans-500.woff2')});font-weight:500}
@font-face{font-family:Mono;src:url(${url('Website/fonts/plex-mono-400.woff2')})}
#c{position:relative;width:1280px;height:560px;background:#0b1020;border-radius:22px;overflow:hidden;font-family:Plex;color:#eef2ff;-webkit-font-smoothing:antialiased}
.b{position:absolute;left:64px;top:50px;display:flex;align-items:center;gap:14px;font-family:Cond;font-weight:600;font-size:30px}
.b img{width:46px;height:46px;border-radius:11px}
.hand{position:absolute;left:64px;top:140px;display:flex;align-items:center;gap:0}
.side{width:168px;height:96px;border-radius:12px;border:1.5px solid #33405c;background:#141c2f;padding:14px 16px;display:flex;flex-direction:column;justify-content:space-between}
.side.r{border-color:#0a6cdc;background:#0f2444}
.side small{font-size:13px;color:#94a3b8;font-weight:500}.side.r small{color:#5cb0ff}
.side span{font-family:Mono;font-size:13px;color:#eef2ff;background:#ffffff10;border-radius:6px;padding:4px 8px;align-self:flex-start}
.side.r span{background:#5cb0ff22}
.gap{width:120px;height:96px;position:relative}
.gap svg{position:absolute;inset:0}
.p{position:absolute;left:64px;top:250px;font-family:Mono;font-size:13.5px;color:#94a3b8}
.w{position:absolute;left:64px;top:296px;display:grid;gap:12px}
.w strong{font-family:Cond;font-weight:600;font-size:46px;line-height:48px;letter-spacing:-.01em}
.w strong i{font-style:normal;color:#5cb0ff}
.w p{font-size:16.5px;color:#94a3b8;margin-top:2px}
.s{position:absolute;left:650px;top:92px;width:1000px;border-radius:14px;border:1px solid #26304a}
</style>
<div id="c">
<div class="b"><img src="${url('assets/icon.png')}" alt="">RemoteSSH</div>
<div class="hand">
  <div class="side"><small>Your computer</small><span>careers.html</span></div>
  <div class="gap"><svg viewBox="0 0 120 96" fill="none" stroke-linecap="round" stroke-linejoin="round">
    <path d="M8 48H104" stroke="#33405c" stroke-width="2" stroke-dasharray="2 8"/>
    <path d="M50 34L64 48L50 62" stroke="#5cb0ff" stroke-width="5"/></svg></div>
  <div class="side r"><small>Your server</small><span>careers.html</span></div>
</div>
<div class="p">SFTP · FTP · FTPS&nbsp;&nbsp;on macOS, Windows and Linux</div>
<div class="w">
  <div><strong>Both sides<i>.</i></strong><p>Your folder and the server's, side by side</p></div>
  <div><strong>Every file moved<i>.</i></strong><p>A queue that retries and resumes</p></div>
  <div><strong>A shell there<i>.</i></strong><p>Opens in the folder you are looking at</p></div>
</div>
<img class="s" src="${url('screenshots/linux/terminal-dark.png')}" alt=""></div>`, 'header.png')

// Feature pictures. The Linux screenshots are 1280 x 800 CSS pixels at 2x; the sites sidebar takes the first 268.
// [screenshot, picture, left, top, width, height]: the part worth showing, in CSS pixels.
for (const [shot, file, left, top, width, height] of [
  ['app-light', 'both-sides', 272, 64, 1008, 460],
  ['terminal-light', 'terminal', 272, 518, 1008, 236],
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
// The Settings dialog on the Mac, cut out of the window (1280 x 800).
for (const t of ['light', 'dark']) {
  await save(readFileSync(root + `screenshots/macos/settings-updates-${t}.png`), root + `Website/images/updates-${t}.png`, [380, 48, 520, 736, 23])
}
await encode('app-light', 'og-image.jpg', 1200, 630, 'image/jpeg', 0.86)
await browser.close()
