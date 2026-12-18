// Makes the GPUI app's icon: Termote's owl inside a rust-coloured cog, for
// the Rust (GPUI) build. Writes crates/app/assets/app-icon.svg and the
// Windows icon app-icon.ico (16 to 256 px, PNG entries), which build.rs puts
// into the exe, and the macOS icon app-icon.icns (16 to 1024 px). The cog is a plain gear, not the Rust project's logo.
//
//   node desktop-gpui/scripts/make-app-icon.mjs [preview-dir]
//
// Renders with sharp from the repository's node_modules (pnpm install).
import { mkdirSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const here = dirname(fileURLToPath(import.meta.url))
const assets = join(here, '..', 'crates', 'app', 'assets')
const require = createRequire(join(here, '..', '..', 'node_modules', '.pnpm', 'node_modules', 'x.js'))
const sharp = require('sharp')

const RUST = '#CE422B'
const DARK = '#101316'
const C = 256

// A cog of n teeth: each tooth a trapezoid between the root and tip circles.
function cog(n, tip, root) {
  const pt = (r, a) => `${(C + r * Math.cos(a)).toFixed(1)} ${(C + r * Math.sin(a)).toFixed(1)}`
  const step = (2 * Math.PI) / n
  let d = ''
  for (let i = 0; i < n; i++) {
    const a = i * step - Math.PI / 2
    // root 0.5 of the step, tooth flanks 0.1 each, tip 0.3
    const pts = [
      pt(root, a - step * 0.25),
      pt(tip, a - step * 0.15),
      pt(tip, a + step * 0.15),
      pt(root, a + step * 0.25),
    ]
    d += `${i === 0 ? 'M' : 'L'}${pts.join(' L')} `
  }
  return `${d}Z`
}

const OWL = 'M28 20 L166 62 L304 20 L282 68 L297 91 L286 203 Q283 226 261 237 L166 280 L71 237 Q49 226 46 203 L35 91 L50 68 Z'
const FACE = 'M68 103 L112 135 L68 167 L68 146 L88 135 L68 124 ZM264 103 L220 135 L264 167 L264 146 L244 135 L264 124 ZM145 175 L187 175 L166 211 Z'
// The owl (276 x 260 from 28,20) centred on the disc. Small sizes get fewer,
// broader teeth, a thinner ring and a bigger owl, so it still reads at 16 px.
function icon({ teeth, tip, root, ring, disc, s }) {
  const tx = (C - 166 * s).toFixed(1)
  const ty = (C - 150 * s + 6).toFixed(1)
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512" role="img" aria-label="Termote (GPUI)">
  <path fill="${RUST}" d="${cog(teeth, tip, root)}"/>
  <circle cx="${C}" cy="${C}" r="${ring}" fill="${RUST}"/>
  <circle cx="${C}" cy="${C}" r="${disc}" fill="${DARK}"/>
  <g transform="translate(${tx} ${ty}) scale(${s})"><path fill="#FFF" d="${OWL}"/><path fill="${DARK}" d="${FACE}"/></g>
</svg>
`
}
const svg = icon({ teeth: 10, tip: 254, root: 214, ring: 220, disc: 186, s: 0.92 })
const small = icon({ teeth: 8, tip: 256, root: 222, ring: 226, disc: 196, s: 1.08 })
writeFileSync(join(assets, 'app-icon.svg'), svg)

const sizes = [16, 24, 32, 48, 64, 128, 256]
const pngs = await Promise.all(
  sizes.map((n) => sharp(Buffer.from(n <= 32 ? small : svg), { density: Math.max(72, ((72 * n) / 512) * 4) }).resize(n, n).png().toBuffer()),
)

// ICO: a 6-byte header, 16 bytes per entry, then each PNG as it is.
const head = Buffer.alloc(6 + 16 * sizes.length)
head.writeUInt16LE(0, 0)
head.writeUInt16LE(1, 2)
head.writeUInt16LE(sizes.length, 4)
let offset = head.length
sizes.forEach((n, i) => {
  const e = 6 + 16 * i
  head.writeUInt8(n >= 256 ? 0 : n, e)
  head.writeUInt8(n >= 256 ? 0 : n, e + 1)
  head.writeUInt8(0, e + 2)
  head.writeUInt8(0, e + 3)
  head.writeUInt16LE(1, e + 4)
  head.writeUInt16LE(32, e + 6)
  head.writeUInt32LE(pngs[i].length, e + 8)
  head.writeUInt32LE(offset, e + 12)
  offset += pngs[i].length
})
writeFileSync(join(assets, 'app-icon.ico'), Buffer.concat([head, ...pngs]))

// ICNS, the macOS app's icon (build-macos.sh puts it in Termote.app): a header
// ('icns', the file's length) then each entry, its type, its length with this
// 8-byte head and a PNG. The 16 and 32 px entries use the small drawing.
const icns = [
  ['icp4', 16], ['ic11', 32], ['icp5', 32], ['ic12', 64], ['ic07', 128],
  ['ic13', 256], ['ic08', 256], ['ic14', 512], ['ic09', 512], ['ic10', 1024],
]
const entries = await Promise.all(
  icns.map(async ([type, n]) => {
    const png = await sharp(Buffer.from(n <= 32 ? small : svg), { density: Math.max(72, ((72 * n) / 512) * 4) }).resize(n, n).png().toBuffer()
    const h = Buffer.alloc(8)
    h.write(type, 0, 'ascii')
    h.writeUInt32BE(png.length + 8, 4)
    return Buffer.concat([h, png])
  }),
)
const icnsHead = Buffer.alloc(8)
icnsHead.write('icns', 0, 'ascii')
icnsHead.writeUInt32BE(8 + entries.reduce((a, e) => a + e.length, 0), 4)
writeFileSync(join(assets, 'app-icon.icns'), Buffer.concat([icnsHead, ...entries]))

const preview = process.argv[2]
if (preview) {
  mkdirSync(preview, { recursive: true })
  for (const n of [256, 32, 16]) {
    writeFileSync(join(preview, `app-icon-${n}.png`), pngs[sizes.indexOf(n)])
  }
  // 16 px blown up, to judge it
  await sharp(pngs[0]).resize(128, 128, { kernel: 'nearest' }).toFile(join(preview, 'app-icon-16-x8.png'))
}
console.log('wrote app-icon.svg, app-icon.ico and app-icon.icns')
