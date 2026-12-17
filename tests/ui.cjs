// Run after cargo build --release --locked, with Playwright and Chromium installed.
// The file picker is simulated. Every geometry, report, recording and FIR runs in Rust.
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { pathToFileURL } = require('node:url')
const { spawnSync } = require('node:child_process')
const { chromium } = require('playwright')

const root = path.resolve(__dirname, '..')
const cli = path.join(root, 'target/release/arraycraft')
const dir = fs.mkdtempSync('/tmp/arraycraft-ui-')
const wav = path.join(dir, 'chirp.wav')
const out = path.join(dir, 'mono.wav')
const fixture = JSON.parse(fs.readFileSync(path.join(root, 'examples/six-mic.arraycraft'), 'utf8'))
const profile = {
  format: 'craft.microphone/1',
  part_id: 'TEST',
  mpn: 'UI-TEST',
  source: 'synthetic fixture',
  basis: 'estimated',
  library_revision: 1,
  library_sha256: '1'.repeat(64),
  model_sha256: '2'.repeat(64),
  port_mm: [0.5, 0, 0],
  axis: [1, 0, 0],
  pattern: 'cardioid',
  response: [
    { hz: 1000, gain_db: -1, phase_deg: 1 },
    { hz: 7000, gain_db: -3, phase_deg: 3 },
  ],
}

// Plane wave from 37 degrees. Evaluate its continuous waveform at each acoustic port.
function recording() {
  const frames = 8192,
    channels = fixture.elements.length,
    rate = 48000,
    angle = (37 * Math.PI) / 180
  const b = Buffer.alloc(44 + 2 * frames * channels)
  b.write('RIFF')
  b.writeUInt32LE(b.length - 8, 4)
  b.write('WAVEfmt ', 8)
  b.writeUInt32LE(16, 16)
  b.writeUInt16LE(1, 20)
  b.writeUInt16LE(channels, 22)
  b.writeUInt32LE(rate, 24)
  b.writeUInt32LE(rate * channels * 2, 28)
  b.writeUInt16LE(2 * channels, 32)
  b.writeUInt16LE(16, 34)
  b.write('data', 36)
  b.writeUInt32LE(b.length - 44, 40)
  fixture.elements.forEach(({ position_mm: [x, y] }, i) => {
    const ahead = (x * Math.cos(angle) + y * Math.sin(angle)) / 343000
    for (let n = 0; n < frames; n++) {
      const t = n / rate + ahead
      const sample = 0.6 * Math.sin(2 * Math.PI * t * (500 + (3250 * rate * t) / frames))
      b.writeInt16LE(Math.round(32768 * sample), 44 + 2 * (channels * n + i))
    }
  })
  fs.writeFileSync(wav, b)
}

const files = new Map(),
  failures = []
let project, report, location, beam

function bridge({ id, action, text, kind }) {
  const success = (value, name = '') => ({ id, ok: true, text: value, name, canceled: false })
  if (action === 'dirty' || action === 'ready') return
  if (action === 'save') {
    const ext = { project: 'arraycraft', report: 'json', positions: 'csv', pattern: 'csv', header: 'h' }[
      kind
    ]
    assert(ext, 'invalid export ' + kind)
    files.set(kind, text)
    return success('', 'demo.' + ext)
  }
  if (action === 'open') return success(files.get('project'), 'demo.arraycraft')
  if (action === 'model') return success(JSON.stringify(profile), 'demo.json')
  assert(
    ['example', 'analyze', 'geometry', 'header', 'profile', 'locate', 'beamform'].includes(action),
    action,
  )
  const args = action === 'example' ? [action] : [action, '-']
  if (action === 'locate' || action === 'beamform') args.push(wav)
  if (action === 'beamform') args.push(out)
  const r = spawnSync(cli, args, {
    input: text || '',
    encoding: 'utf8',
    maxBuffer: 8 << 20,
    timeout: 10000,
  })
  if (r.error) throw r.error
  if (r.status !== 0) return { id, ok: false, text: JSON.parse(r.stderr).error }
  if (action === 'analyze') {
    project = JSON.parse(text)
    report = JSON.parse(r.stdout)
  }
  if (action === 'locate') location = JSON.parse(r.stdout)
  if (action === 'beamform') beam = JSON.parse(r.stdout)
  return success(
    r.stdout,
    action === 'beamform' ? path.basename(out) : action === 'locate' ? path.basename(wav) : '',
  )
}

async function run() {
  recording()
  const browser = await chromium.launch({ headless: true })
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } })
  page.setDefaultTimeout(5000)
  page.on('pageerror', (error) => failures.push(error.message))
  page.on('console', (message) => {
    if (message.type() === 'error') failures.push(message.text())
  })
  await page.exposeFunction('testBridge', bridge)
  await page.addInitScript(() => {
    window.testUpdates = 0
    window.testSaved = []
    window.testBeam = false
    const postMessage = async (m) => {
      const reply = await window.testBridge(m)
      if (!reply) return
      window.arraycraftReceive(reply)
      if (m.action === 'analyze' && reply.ok) window.testUpdates++
      if (m.action === 'save' && reply.ok) window.testSaved.push(m.kind)
      if (m.action === 'beamform' && reply.ok) window.testBeam = true
    }
    window.webkit = { messageHandlers: { arraycraft: { postMessage } } }
  })
  const click = (sel) => page.locator(sel).click()
  const snap = (name) => page.screenshot({ path: path.join(dir, name + '.png') })
  const ready = (after = 0) =>
    page.waitForFunction((n) => document.body.dataset.state === 'ready' && window.testUpdates > n, after)
  async function change(fn) {
    const before = await page.evaluate(() => window.testUpdates)
    await fn()
    await ready(before)
  }
  const number = (id, value) =>
    change(async () => {
      await page.fill('#' + id, String(value))
      await page.locator('#' + id).blur()
    })
  const visible = (sel) => page.locator(sel).waitFor({ state: 'visible' })
  const canvas = async (id) => {
    await visible('#' + id)
    await page.waitForFunction((name) => {
      const c = document.getElementById(name)
      if (c.clientWidth < 100 || c.clientHeight < 60) return false
      const ctx = c.getContext('2d')
      if (!ctx) return false
      const pixels = ctx.getImageData(0, 0, c.width, c.height).data
      const packed = new Uint32Array(pixels.buffer)
      for (let i = 0; i < packed.length; i += 31) if (packed[i] !== packed[0]) return true
      return false
    }, id)
  }

  try {
    await page.goto(pathToFileURL(path.join(root, 'ui/index.html')).href)
    await ready()
    assert.equal(project.elements.length, 6)
    assert.equal(await page.locator('#channels tr').count(), 6)
    assert(Math.abs(report.aperture_mm - 50) < 1e-8)
    assert.match(await page.textContent('#aperture'), /50/)
    assert.match(await page.textContent('#width'), /71|72/)
    await canvas('plan')
    await canvas('polar')
    for (const [width, height] of [
      [1440, 900],
      [1024, 700],
    ]) {
      await page.setViewportSize({ width, height })
      await page.waitForFunction(
        () =>
          document.body.scrollWidth <= innerWidth + 1 &&
          document.querySelector('footer').getBoundingClientRect().bottom <= innerHeight + 1,
      )
      const columns = await page.locator('main > *').evaluateAll((nodes) =>
        nodes.map((e) => {
          const b = e.getBoundingClientRect()
          return [b.left, b.right]
        }),
      )
      for (let i = 1; i < columns.length; i++) assert(columns[i][0] + 1 >= columns[i - 1][1])
      await canvas('plan')
      await snap('home-' + width)
    }
    await click('#sphereTab')
    await click('#sweepTab')
    await click('#vertical')
    await canvas('surface')
    await canvas('sweep')
    await canvas('polar')
    await snap('3d-narrow')
    const surface = page.locator('#surface')
    const before = await surface.evaluate((el) => el.toDataURL())
    const b = await surface.boundingBox()
    await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2)
    await page.mouse.down()
    await page.mouse.move(b.x + b.width * 0.7, b.y + b.height * 0.6, { steps: 5 })
    await page.mouse.up()
    assert((await surface.evaluate((el) => el.toDataURL())) !== before, '3D view did not rotate')
    await page.hover('#sweep')
    assert.match(await page.textContent('#sweepLabel'), /Hz/)
    await page.setViewportSize({ width: 1440, height: 900 })
    await snap('3d')
    await click('#planTab')
    await click('#channelTab')
    await click('#horizontal')

    // Typing back to the original value may omit the browser's change event.
    await page.fill('#frequency_hz', '400')
    await page.fill('#frequency_hz', '4000')
    await page.locator('#frequency_hz').blur()
    await ready()
    assert.equal(await page.isEnabled('#export'), true)
    assert.equal(await page.isVisible('#changed'), false)

    await page.fill('#name', '交互复验')
    await page.locator('#name').blur()
    await ready()
    await click('[data-command="new"]')
    await visible('#notice')
    await click('#noticeCancel')
    assert.equal(await page.inputValue('#name'), '交互复验')
    await visible('#changed')
    await click('[data-command="save"]')
    await page.waitForFunction(() => window.testSaved.includes('project'))
    await page.locator('#changed').waitFor({ state: 'hidden' })
    assert.equal(JSON.parse(files.get('project')).name, '交互复验')
    await change(() => click('[data-command="new"]'))
    assert.notEqual(project.name, '交互复验')
    await change(() => click('[data-command="open"]'))
    assert.equal(project.name, '交互复验')
    for (const kind of ['report', 'positions', 'pattern', 'header']) {
      await click('#export')
      await click('[data-output="' + kind + '"]')
      await page.waitForFunction(
        (k) => window.testSaved.includes(k) && document.getElementById('exports').hidden,
        kind,
      )
      assert(files.has(kind), 'missing export ' + kind)
    }
    assert(files.get('report').includes(report.project_sha256))
    assert(files.get('positions').includes('M6'))
    assert(files.get('pattern').trim().split('\n').length >= 360)
    assert(files.get('header').includes('arraycraft_delay_sum'))

    await click('#record')
    await click('#choose')
    await page.waitForFunction(() => document.getElementById('doa').textContent.includes('37'))
    assert.equal(location.azimuth_deg, 37)
    await snap('locate')
    await click('#beam')
    await page.waitForFunction(() => window.testBeam && !document.getElementById('beam').disabled)
    assert.match(await page.textContent('#audioMeta'), /已导出/)
    assert.equal(beam.beam.azimuth_deg, 0)
    assert.equal(fs.readFileSync(out).readUInt16LE(22), 1)
    await change(() => click('#steer'))
    assert.equal(project.azimuth_deg, 37)
    assert.equal(report.peak_deg, 37)
    await click('#record')
    assert.match(await page.textContent('#micInfo'), /37°/)
    await click('#audioDialog .close')

    await click('#model')
    await visible('#modelDialog')
    await snap('model')
    await change(() => click('#import'))
    assert.equal(project.microphone.mpn, profile.mpn)
    assert.equal(report.common_response.gain_db, -2)
    assert.deepEqual(
      project.elements.map((e) => e.position_mm),
      fixture.elements.map((e) => e.position_mm),
    )
    await click('#model')
    await change(() => click('#ideal'))
    assert(!project.microphone)
    await number('azimuth_deg', 0)
    await change(() => click('#near'))
    await number('focus_mm', 420)
    assert.equal(project.focus_mm, 420)
    await snap('focus')
    await change(() => click('#far'))
    assert.equal(project.focus_mm, null)

    await change(() => click('[data-shape="line"]'))
    await number('count', 4)
    if (project.elements[0].position_mm[1] !== -30) await number('spacing_mm', 20)
    assert(Math.abs(report.azimuth_db[60] + 12.4221545) < 1e-5)
    await change(() => click('[data-shape="grid"]'))
    await number('cols', 4)
    assert.equal(project.elements.length, 8)
    await click('#record')
    assert.equal(await page.isDisabled('#beam'), true)
    assert.equal(await page.isDisabled('#steer'), true)
    await click('#audioDialog .close')
    await page.locator('#channels tr').first().click()
    await visible('#channelEditor')
    await page.locator('#xyz input').nth(2).fill('1.5')
    await page.fill('#gain', '-3')
    await snap('channel')
    await change(() => click('#applyChannel'))
    assert.equal(project.elements[0].position_mm[2], 1.5)
    assert.equal(project.elements[0].gain_db, -3)
    await visible('#customHint')
    await change(() => click('#add'))
    assert.equal(project.elements.length, 9)
    await change(() => click('[data-command="undo"]'))
    assert.equal(project.elements.length, 8)

    await page.fill('#frequency_hz', '0')
    await page.locator('#frequency_hz').blur()
    await page.waitForFunction(() => document.getElementById('export').disabled)
    await number('frequency_hz', 2200)
    assert.equal(project.frequency_hz, 2200)
    await page.fill('#frequency_hz', '0')
    await page.locator('#frequency_hz').blur()
    await page.waitForFunction(() => document.body.dataset.state === 'error')
    await change(() => click('[data-command="undo"]'))
    assert.equal(await page.inputValue('#frequency_hz'), '2200')
    assert.equal(await page.isEnabled('#export'), true)
    // Defer Finder requests until the current dialog closes and protect unsaved changes.
    await page.locator('#channels tr').first().click()
    await page.evaluate((p) => {
      window.arraycraftOpen(JSON.stringify(p), 'six-mic.arraycraft')
    }, fixture)
    assert.equal(await page.isHidden('#notice'), true)
    await click('#channelEditor .dialogActions .close')
    await visible('#notice')
    await click('#noticeCancel')
    assert.equal(project.elements.length, 8)
    await page.evaluate((p) => {
      window.arraycraftOpen(JSON.stringify(p), 'six-mic.arraycraft')
    }, fixture)
    await change(() => click('#noticeOK'))
    assert.equal(project.elements.length, 6)
    assert.equal(await page.isHidden('#changed'), true)
    // A malformed file must never replace the current project.
    await page.evaluate(() => window.arraycraftOpen('{"format":"invalid"}', 'broken.arraycraft'))
    await visible('#notice')
    assert.match(await page.textContent('#noticeTitle'), /无法打开/)
    await click('#noticeOK')
    await ready()
    assert.equal(project.elements.length, 6)
    assert.deepEqual(failures, [])
    console.log('ArrayCraft UI OK', dir)
  } catch (error) {
    await snap('failure')
    console.error(
      dir,
      failures,
      await page.evaluate(() => [
        document.body.dataset.state,
        document.querySelector('#status')?.textContent,
        document.querySelector('dialog[open]')?.id,
      ]),
    )
    throw error
  } finally {
    await browser.close()
  }
}
run().catch((e) => {
  console.error(e)
  process.exitCode = 1
})
