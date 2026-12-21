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
let wav = path.join(dir, 'chirp.wav')
const out = path.join(dir, 'mono.wav')
const adaptive = path.join(dir, 'MVDR.wav')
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

// Plane wave from 37 degrees, or directly overhead for the vertical line.
function recording(design = fixture, destination = wav, degrees = 37) {
  const frames = 8192,
    channels = fixture.elements.length,
    rate = 48000,
    angle = (degrees * Math.PI) / 180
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
  design.elements.forEach(({ position_mm: [x, y, z] }, i) => {
    const ahead = (design.elevation_deg === 90 ? z : x * Math.cos(angle) + y * Math.sin(angle)) / 343000
    for (let n = 0; n < frames; n++) {
      const t = n / rate + ahead
      const sample = 0.6 * Math.sin(2 * Math.PI * t * (500 + (3250 * rate * t) / frames))
      b.writeInt16LE(Math.round(32768 * sample), 44 + 2 * (channels * n + i))
    }
  })
  fs.writeFileSync(destination, b)
}

const files = new Map(),
  failures = []
let project, report, location, beam, recordingId, cancelAudio = false
let calibration, inspectedStamp, holdCalibration
let spatialReport, adaptiveReport, holdSpectrum, cancelSpatial = false
let trials, stamps, verification, verificationBatch, verificationId, holdVerification, cancelVerification
const first = path.join(dir, 'Verify-121.wav')
const second = path.join(dir, 'Verify-359.wav')
const portPair = fs.readFileSync(path.join(root, 'examples/antenna-two-port.json'), 'utf8')
let antennaFile, antennaInput, antennaResult, antennaReport, holdAntenna
const board = {
  format: 'pcbcraft.array-placements/1',
  board_sha256: '3'.repeat(64),
  revision: 8,
  thickness_nm: 1600000,
  library_sha256: profile.library_sha256,
  library_revision: profile.library_revision,
  part_id: profile.part_id,
  mpn: profile.mpn,
  dnp: ['MIC7'],
  placements: [4, 2, 6, 3, 1, 5].map((n) => ({
    reference: 'MIC' + n,
    side: n > 4 ? 'bottom' : 'top',
    rotation_deg: 60 * (n - 1),
    model_key: '4'.repeat(64),
    origin_nm: fixture.elements[n - 1].position_mm.slice(0, 2).map((x) => Math.round(x * 1e6)),
  })),
}
let pcbFile = JSON.stringify(board)
const pcbRequests = []
const verificationInputs = new Map()

function bridge({ id, action, text, kind }) {
  const success = (value, name = '') => ({ id, ok: true, text: value, name, canceled: false })
  if (action === 'dirty' || action === 'ready') return
  if (action === 'antenna-file') {
    antennaInput = id
    return antennaFile ? success(antennaFile, 'Array.json') : { id, ok: false, canceled: true }
  }
  if (action === 'antenna-save') {
    assert.equal(kind, String(antennaResult))
    files.set('antenna', antennaReport)
    return success('', 'Antenna.json')
  }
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
  if (action === 'pcb-file') return pcbFile ? success(pcbFile, 'ring-06.json') : { id, ok: false, canceled: true }
  if (action === 'pcb') pcbRequests.push(text)
  const spatial = action === 'spectrum' || action === 'mvdr-beam'
  const verifying = ['verification-files', 'verification-json', 'verify', 'verification-save'].includes(action)
  if (verifying || spatial || action === 'calibrate' || action === 'check-recording') {
    assert.equal(JSON.parse(kind).id, recordingId)
    if (fs.statSync(wav).mtimeMs !== inspectedStamp)
      return { id, ok: false, text: '录音已更改，请重新选择 WAV。' }
    if (action === 'check-recording') return success('')
  }
  if (verifying) {
    if (action === 'verification-json') {
      const name = { placement: 'Board', microphone: 'Microphone', capture: 'Capture' }[JSON.parse(kind).role] + '.json'
      verificationInputs.set(id, path.join(process.env.ARRAYCRAFT_VERIFICATION_DEMO, name))
      return success('', name)
    }
    if (action === 'verification-files') {
      if (!trials) return { id, ok: false, canceled: true }
      verificationBatch = id
      stamps = trials.map((p) => fs.statSync(p).mtimeMs)
      return success(JSON.stringify(trials.map((p) => path.basename(p))))
    }
    assert.equal(JSON.parse(kind).batch, verificationBatch)
    if (trials.some((p, i) => fs.statSync(p).mtimeMs !== stamps[i]))
      return { id, ok: false, text: '复验录音已更改，请重选 WAV。' }
    if (action === 'verification-save') {
      assert.equal(JSON.parse(kind).report, verificationId)
      if (cancelVerification) return { id, ok: false, canceled: true }
      files.set('verification', verification)
      return success('', 'Verification.json')
    }
  }
  assert(
    verifying || spatial || ['example', 'analyze', 'geometry', 'header', 'profile', 'pcb', 'inspect-audio', 'beamform', 'calibrate', 'antenna'].includes(action),
    action,
  )
  const args = action === 'example' ? [action] : [action, '-']
  if (action === 'verify') {
    args.push(wav, ...trials)
    const checks = JSON.parse(kind).checks
    if (checks) args.push('--check-pcb', ...checks.map((id) => verificationInputs.get(id)))
  }
  if (action === 'inspect-audio') {
    recordingId = null
    if (cancelAudio) return { id, ok: false, canceled: true }
    args.push(wav)
  }
  if (action === 'beamform') {
    assert(recordingId && String(recordingId) === kind)
    args.push(wav, out)
  }
  if (action === 'calibrate') {
    const { azimuth_deg, elevation_deg } = JSON.parse(kind)
    args.push(wav, String(azimuth_deg), String(elevation_deg))
  }
  if (spatial) {
    const { loading, sources, method } = JSON.parse(kind)
    if (action === 'spectrum') args.push(wav, method, String(sources), String(loading))
    else if (cancelSpatial) return { id, ok: false, canceled: true }
    else args.push(wav, adaptive, String(loading))
  }
  const r = spawnSync(cli, args, {
    input: text || '',
    encoding: 'utf8',
    maxBuffer: 32 << 20,
    timeout: 10000,
  })
  if (r.error) throw r.error
  if (r.status !== 0) return { id, ok: false, text: JSON.parse(r.stderr).error }
  if (action === 'analyze') {
    project = JSON.parse(text)
    report = JSON.parse(r.stdout)
  }
  if (action === 'inspect-audio') {
    location = JSON.parse(r.stdout)
    recordingId = id
    inspectedStamp = fs.statSync(wav).mtimeMs
  }
  if (action === 'calibrate') {
    calibration = JSON.parse(r.stdout)
    if (holdCalibration) return new Promise((done) => { holdCalibration = () => done(success(r.stdout)) })
  }
  if (action === 'beamform') beam = JSON.parse(r.stdout)
  if (action === 'antenna') {
    assert.equal(kind, String(antennaInput))
    antennaResult = id
    antennaReport = JSON.parse(r.stdout)
    if (holdAntenna) return new Promise((done) => { holdAntenna = () => done(success(r.stdout)) })
  }
  if (action === 'verify') {
    verification = JSON.parse(r.stdout)
    verificationId = id
    if (holdVerification) return new Promise((done) => { holdVerification = () => done(success(r.stdout)) })
  }
  if (action === 'spectrum') {
    spatialReport = JSON.parse(r.stdout)
    if (holdSpectrum) return new Promise((done) => { holdSpectrum = () => done(success(r.stdout)) })
  }
  if (action === 'mvdr-beam') {
    adaptiveReport = JSON.parse(r.stdout)
    return success(r.stdout, path.basename(adaptive))
  }
  return success(
    r.stdout,
    action === 'beamform' ? path.basename(out) : action === 'inspect-audio' ? path.basename(wav) : '',
  )
}

async function run() {
  recording()
  const browser = await chromium.launch({ headless: true, executablePath: process.env.ARRAYCRAFT_CHROMIUM })
  const page = await browser.newPage({
    viewport: { width: 1440, height: 900 },
    colorScheme: process.env.ARRAYCRAFT_TEST_THEME || 'light',
  })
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
  const snap = async (name) => {
    await page.screenshot({ path: path.join(dir, name + '.png') })
    if (process.env.ARRAYCRAFT_TEST_TRANSLATIONS === '1' && name !== 'failure')
      await require('./locale.cjs').checkLocale(page, name)
  }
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
  const choiceContrast = (choose = false) =>
    page.locator('#choose').evaluate((button, start) => {
      if (start) {
        button.click()
        if (!button.disabled) throw Error('WAV picker should be disabled while checking audio')
      }
      const luminance = (color) => {
        const [r, g, b] = color.match(/\d+/g).map((c) => {
          const x = Number(c) / 255
          return x <= 0.04045 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4
        })
        return 0.2126 * r + 0.7152 * g + 0.0722 * b
      }
      const style = getComputedStyle(button)
      const background = style.backgroundColor === 'rgba(0, 0, 0, 0)'
        ? getComputedStyle(button.closest('.panel')).backgroundColor
        : style.backgroundColor
      const fg = luminance(style.color) + 0.05
      const bg = luminance(background) + 0.05
      return style.opacity === '1' ? Math.max(bg, fg) / Math.min(bg, fg) : 0
    }, choose)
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
    assert.equal(await page.isDisabled('#pcbImport'), true)
    assert(await page.locator('#pcbImport').evaluate((b) =>
      b.getBoundingClientRect().bottom <= document.querySelector('#settings').getBoundingClientRect().bottom))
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
    assert(await page.isDisabled('#calibrate'))
    assert(await page.isDisabled('#spatial'))
    assert((await choiceContrast()) >= 4.5, 'WAV picker contrast')
    await page.hover('#choose')
    assert((await choiceContrast()) >= 4.5, 'WAV picker hover contrast')
    assert((await choiceContrast(true)) >= 4.5, 'WAV picker busy contrast')
    await page.waitForFunction(() => document.getElementById('doa').textContent.includes('37'))
    assert.equal(location.azimuth_deg, 37)
    await snap('locate')
    await click('#audioDialog .close')
    const originalProject = project
    const originalRecording = recordingId
    const openAntenna = async (raw) => {
      antennaFile = raw
      await click('#antennaChoose')
      await page.waitForSelector('#antennaReview:visible, #antennaError:visible')
      assert(await page.isVisible('#antennaReview'), await page.textContent('#antennaError'))
      await canvas('antennaPlot')
    }
    const closeAntenna = '#antennaDialog .dialogActions .close'
    await click('#antenna')
    assert(await page.isDisabled('#antennaSave'))
    await snap('antenna-empty')
    await openAntenna(portPair)
    assert.equal(antennaReport.elements.length, 2)
    assert.match(await page.textContent('#antennaCoupling'), /未应用/)
    const co = await page.textContent('#antennaCo')
    await page.selectOption('#antennaPol', 'phi')
    await visible('#antennaReview')
    assert.equal(await page.textContent('#antennaCross'), co)
    await click('#antennaSave')
    await page.waitForSelector('#antennaStatus:text("已导出")')
    assert.equal(files.get('antenna').co_polarization, 'phi')
    await page.selectOption('#antennaAzimuth', '180')
    await page.locator('#antennaPlot').click({position:{x:51, y:48}})
    assert.equal(await page.inputValue('#antennaAzimuth'), '0')
    const coupled = JSON.parse(portPair)
    coupled.coupling = {
      source: 'synthetic',
      frequency_hz: coupled.frequency_hz,
      element_ids: ['P1', 'P2'],
      transfer: [[[0.5, 0], [0, 0]], [[0, 0], [0.5, 0]]],
    }
    await openAntenna(JSON.stringify(coupled))
    assert.match(await page.textContent('#antennaCoupling'), /已应用/)
    await snap('antenna-coupled')
    const single = coupled.models.synthetic
    await openAntenna(JSON.stringify(single))
    assert.equal(antennaReport.elements.length, 1)
    assert.equal(antennaReport.incident_power_w, 1)
    single.fields[0].hz++
    antennaFile = JSON.stringify(single)
    await click('#antennaChoose')
    await visible('#antennaError')
    assert.match(await page.textContent('#antennaError'), /单一频率/)
    assert(await page.isDisabled('#antennaSave'))
    antennaFile = portPair.replace('"frequency_hz":', '"frequency_hz": 1, "frequency_hz":')
    await click('#antennaChoose')
    await page.waitForSelector('#antennaError:text("duplicate")')
    assert(await page.isDisabled('#antennaSave'))
    antennaFile = portPair
    holdAntenna = true
    await click('#antennaChoose')
    await page.waitForSelector('#antennaStatus:text("正在计算")')
    await click(closeAntenna)
    await click('#antenna')
    holdAntenna()
    holdAntenna = null
    assert(await page.isDisabled('#antennaSave'))
    const antennaDemo = process.env.ARRAYCRAFT_ANTENNA_DEMO
    if (antennaDemo) {
      await openAntenna(fs.readFileSync(path.join(antennaDemo, 'Array.json'), 'utf8'))
      assert.deepEqual(antennaReport, JSON.parse(fs.readFileSync(path.join(antennaDemo, 'Result.json'), 'utf8')))
      assert(!antennaReport.peak.azimuth_defined)
      assert.match(await page.textContent('#antennaDirection'), /极点无方位/)
      assert.doesNotMatch(await page.textContent('#antennaDirection'), /225°/)
      await snap('antenna-array')
      await click('#antennaPeak')
      assert.equal(await page.textContent('#antennaAxis'), '基底标签')
      await snap('antenna-pole')
      await page.selectOption('#antennaElevation', '0')
      await page.selectOption('#antennaAzimuth', '0')
      assert.equal(await page.textContent('#antennaTotal'), '—')
      await page.selectOption('#antennaElevation', '45')
      await page.selectOption('#antennaPol', 'ludwig3_y')
      await visible('#antennaReview')
      assert.equal(antennaReport.co_polarization, 'ludwig3_y')
      await page.setViewportSize({ width: 1024, height: 680 })
      await click('#antennaSave')
      await page.waitForSelector('#antennaStatus:text("已导出")')
      assert.equal(files.get('antenna').fields.length, 2664)
      assert(await page.locator('#antennaDialog').evaluate((d) =>
        [d, d.querySelector('section')].every((el) => el.scrollWidth === el.clientWidth && el.scrollHeight === el.clientHeight)))
      await snap('antenna-compact')
      await page.setViewportSize({ width: 1440, height: 900 })
    }
    await click(closeAntenna)
    assert.equal(project, originalProject)
    assert.equal(recordingId, originalRecording)
    await click('#record')
    const beforeSpatial = project
    const spatialClose = '#spatialDialog .dialogActions .close'
    const calculateSpectrum = async (method) => {
      await click('#spatialRun')
      await page.waitForSelector('#spatialReview:visible, #spatialError:visible')
      assert(await page.isVisible('#spatialReview'), await page.textContent('#spatialError'))
      assert.equal(spatialReport.method, method)
      assert.equal(spatialReport.spectrum_db.length, 360)
      assert.equal(spatialReport.sources, 1)
      assert(Math.abs(spatialReport.peaks[0].azimuth_deg - 37) <= 2)
      await canvas('spatialPlot')
    }
    await click('#spatial')
    assert.equal(await page.inputValue('#spatialLoading'), '1')
    await page.fill('#sourceCount', '6')
    assert(await page.isDisabled('#spatialRun'))
    await page.fill('#sourceCount', '1')
    await page.fill('#spatialLoading', '0')
    assert(await page.isDisabled('#spatialRun'))
    assert(await page.isDisabled('#spatialBeam'))
    await page.fill('#spatialLoading', '1.5')
    await calculateSpectrum('mvdr')
    assert.equal(spatialReport.loading, 0.015)
    assert(await page.isDisabled('#spatialApply'))
    await snap('spatial-mvdr')
    await click('#spatialMusic')
    assert(await page.isHidden('#spatialReview'))
    await calculateSpectrum('music')
    assert.equal(spatialReport.loading, null)
    const selectPeak = () => page.locator('#spatialTargets label').nth(1).click()
    await selectPeak()
    assert(await page.isEnabled('#spatialApply'))
    await page.setViewportSize({ width: 1024, height: 680 })
    assert(await page.locator('#spatialDialog').evaluate((d) => d.scrollWidth === d.clientWidth))
    await snap('spatial-compact')
    cancelSpatial = true
    await click('#spatialBeam')
    await page.waitForFunction(() => document.getElementById('spatialStatus').textContent.includes('取消'))
    cancelSpatial = false
    assert(!fs.existsSync(adaptive))
    await click('#spatialBeam')
    await page.waitForSelector('#spatialStatus:text("已导出"), #spatialError:visible')
    assert.match(await page.textContent('#spatialStatus'), /已导出 MVDR.wav/)
    assert.equal(adaptiveReport.azimuth_deg, spatialReport.peaks[0].azimuth_deg)
    assert.equal(adaptiveReport.loading, 0.015)
    assert.equal(fs.readFileSync(adaptive).readUInt16LE(22), 1)
    assert.equal(fs.statSync(adaptive).size, 44 + 8192 * 2)
    assert.equal(project, beforeSpatial)
    await page.fill('#spatialLoading', '2')
    assert(await page.isHidden('#spatialReview'))
    assert(await page.isDisabled('#spatialApply'))
    await calculateSpectrum('music')
    await selectPeak()
    fs.utimesSync(wav, new Date(), new Date(inspectedStamp + 10000))
    await click('#spatialApply')
    await visible('#spatialError')
    assert.match(await page.textContent('#spatialError'), /录音已更改/)
    assert(await page.isDisabled('#spatialApply'))
    assert.equal(project, beforeSpatial)
    await click(spatialClose)
    await click('#choose')
    await page.waitForFunction(() => !document.getElementById('spatial').disabled)
    await click('#spatial')
    holdSpectrum = true
    await click('#spatialRun')
    await page.waitForFunction(() => document.getElementById('spatialRun').disabled)
    await click(spatialClose)
    await click('#spatial')
    holdSpectrum()
    holdSpectrum = null
    assert(await page.isHidden('#spatialReview'))
    await page.fill('#sourceCount', '1')
    await calculateSpectrum('mvdr')
    await selectPeak()
    await change(() => click('#spatialApply'))
    assert(await page.isHidden('#audioDialog'))
    assert.equal(project.azimuth_deg, spatialReport.peaks[0].azimuth_deg)
    await change(() => click('[data-command="undo"]'))
    assert.deepEqual(project, beforeSpatial)
    await page.setViewportSize({ width: 1440, height: 900 })
    await click('#record')
    await click('#choose')
    await page.waitForFunction(() => !document.getElementById('beam').disabled)
    await click('#beam')
    await page.waitForFunction(() => window.testBeam && !document.getElementById('beam').disabled)
    assert.match(await page.textContent('#audioMeta'), /已导出/)
    assert.equal(beam.beam.azimuth_deg, 0)
    assert.equal(fs.readFileSync(out).readUInt16LE(22), 1)
    const beforeCalibration = project
    const preview = async () => {
      await click('#calPreview')
      await page.waitForSelector('#calReview:visible, #calError:visible')
      assert(await page.isVisible('#calReview'), await page.textContent('#calReason'))
      assert.equal(await page.locator('#calRows tr').count(), 6)
      assert.match(await page.textContent('#calRows tr:first-child'), /M1.*参考.*1\.000/)
      assert.equal(calibration.reference, 'M1')
      assert(await page.isDisabled('#calApply'))
    }
    const enterCalibration = async () => {
      await click('#calibrate')
      await visible('#calDialog')
      assert.equal(await page.inputValue('#calAz'), '')
      assert.equal(await page.inputValue('#calEl'), '')
      assert(await page.isDisabled('#calPreview'))
      assert(await page.isHidden('#calVerify'))
      await page.fill('#calAz', '37')
      await page.fill('#calEl', '0')
    }
    await enterCalibration()
    await page.fill('#calEl', '91')
    assert(await page.isDisabled('#calPreview'))
    await page.fill('#calEl', '0')
    await preview()
    await snap('cal-preview')
    await click('#calVerify')
    await visible('#verifyDialog')
    assert.equal(await page.inputValue('#verifySource'), 'unspecified')
    assert.equal(await page.locator('#verifyChannels li').count(), 6)
    assert(await page.isDisabled('#verifyRun'))
    assert(await page.isDisabled('#verifySave'))
    const openTrials = async (paths) => {
      trials = paths
      await click('#verifyChoose')
      await page.waitForFunction((n) => document.querySelectorAll('#verifyRows input').length === n, paths.length)
      assert(!(await page.isChecked('#verifyConfirmed')))
      assert(await page.isDisabled('#verifySave'))
    }
    const bearing = (n) => page.locator('#verifyRows input').nth(n)
    const verify = async (status) => {
      await click('#verifyRun')
      await page.waitForSelector('#verifySummary:visible, #verifyError:visible')
      assert(await page.isVisible('#verifySummary'), await page.textContent('#verifyError'))
      assert.equal(verification.status, status)
      assert(await page.isEnabled('#verifySave'))
    }
    const backToCal = '#verifyDialog .dialogActions .close'
    await snap('verify-empty')
    fs.copyFileSync(wav, first)
    await openTrials([first])
    await bearing(0).fill('121')
    assert(await page.isDisabled('#verifyRun'))
    await click('#verifyConfirmed')
    await click('#verifyRun')
    await visible('#verifyError')
    assert.match(await page.textContent('#verifyError'), /重复/)
    await snap('verify-reused')
    recording(fixture, first, 121)
    recording(fixture, second, 359)
    await openTrials([first, second])
    await page.selectOption('#verifySource', 'synthetic')
    await page.fill('#verifyLimit', '181')
    await bearing(0).fill('121')
    await bearing(1).fill('1')
    await click('#verifyConfirmed')
    assert(await page.isDisabled('#verifyRun'))
    await page.fill('#verifyLimit', '5')
    await bearing(1).fill('-361')
    assert(await page.isDisabled('#verifyRun'))
    await bearing(1).fill('1')
    await verify('pass')
    assert(await page.isHidden('#verifyCheckLabel'))
    assert.equal(verification.pcb_check.status, 'unmapped')
    assert.equal(verification.hardware_validation, 'unverified')
    assert.equal(verification.source, 'synthetic')
    assert.equal(verification.rows[1].after.error_deg, -2)
    assert.match(await page.textContent('#verifyRows'), /359°\s+-2°/)
    assert.match(await page.textContent('#verifyMean'), /1° → 1°/)
    assert.match(await page.textContent('#verifyWorst'), /2° → 2°/)
    assert.deepEqual(verification.channels, project.elements.map((e) => e.id))
    await snap('verify-pass')
    cancelVerification = true
    await click('#verifySave')
    await page.waitForSelector('#verifyStatus:text("已取消")')
    cancelVerification = false
    assert(!files.has('verification'))
    await click('#verifySave')
    await page.waitForSelector('#verifyStatus:text("已导出")')
    assert.deepEqual(files.get('verification'), verification)
    await page.fill('#verifyLimit', '0')
    assert(await page.isHidden('#verifySummary'))
    assert(await page.isDisabled('#verifySave'))
    await verify('fail')
    assert.match(await page.textContent('#verifyVerdict'), /超限/)
    await snap('verify-fail')
    await page.fill('#verifyLimit', '')
    await page.setViewportSize({ width: 1024, height: 680 })
    await verify('unrated')
    assert(await page.locator('#verifyDialog').evaluate((d) => d.scrollWidth === d.clientWidth && d.scrollHeight === d.clientHeight))
    await snap('verify-compact')
    await click('#verifyConfirmed')
    assert(await page.isHidden('#verifySummary'))
    assert(await page.isDisabled('#verifyRun'))
    await click('#verifyConfirmed')
    await verify('unrated')
    await page.selectOption('#verifySource', 'unspecified')
    assert(await page.isHidden('#verifySummary'))
    await bearing(0).fill('201')
    await verify('ambiguous')
    assert.match(await page.textContent('#verifyVerdict'), /歧义/)
    await snap('verify-ambiguous')
    fs.utimesSync(first, new Date(), new Date(stamps[0] + 30000))
    await click('#verifySave')
    await visible('#verifyError')
    assert.match(await page.textContent('#verifyError'), /已更改/)
    assert(await page.isDisabled('#verifySave'))
    const fullBatch = Array.from({ length: 32 }, (_, i) => path.join(dir, 'Verify-' + i + '-batch.wav'))
    fullBatch.forEach((p, i) => recording(fixture, p, i * 10))
    await openTrials(fullBatch)
    assert(await page.locator('#verifyTable').evaluate((table) => table.scrollHeight > table.clientHeight))
    assert(await page.locator('#verifyDialog').evaluate((d) => d.scrollWidth === d.clientWidth))
    await page.selectOption('#verifySource', 'recorded')
    await click('#verifyConfirmed')
    assert(await page.isDisabled('#verifyRun'))
    trials = null
    await click('#verifyChoose')
    await page.waitForSelector('#verifyStatus:text("已取消选择")')
    assert.equal(await page.locator('#verifyRows input').count(), 0)
    assert(await page.isDisabled('#verifyRun'))
    await openTrials([first])
    await bearing(0).fill('121')
    await click('#verifyConfirmed')
    holdVerification = true
    await click('#verifyRun')
    await page.waitForFunction(() => document.getElementById('verifyRun').disabled)
    await click(backToCal)
    await click('#calVerify')
    holdVerification()
    holdVerification = null
    assert(await page.isHidden('#verifySummary'))
    assert(await page.isDisabled('#verifySave'))
    await click(backToCal)
    await page.setViewportSize({ width: 1440, height: 900 })
    assert(await page.isDisabled('#calApply'))
    assert.equal(project, beforeCalibration)
    await click('#calConfirmed')
    assert(await page.isEnabled('#calApply'))
    await page.fill('#calAz', '38')
    assert(await page.isHidden('#calReview'))
    assert(await page.isHidden('#calVerify'))
    assert(await page.isDisabled('#calApply'))
    assert.equal(await page.isChecked('#calConfirmed'), false)
    await snap('cal-changed')
    await page.fill('#calAz', '37')
    holdCalibration = true
    await click('#calPreview')
    await page.waitForFunction(() => document.querySelector('#calPreview').disabled)
    await click('#calDialog .dialogActions .close')
    await enterCalibration()
    holdCalibration()
    holdCalibration = null
    assert(await page.isHidden('#calReview'))
    assert.equal(project, beforeCalibration)
    await preview()
    await click('#calConfirmed')
    fs.utimesSync(wav, new Date(), new Date(inspectedStamp + 10000))
    await click('#calApply')
    await visible('#calError')
    assert.match(await page.textContent('#calReason'), /录音已更改/)
    assert(await page.isDisabled('#calApply'))
    assert.equal(project, beforeCalibration)
    await snap('cal-error')
    await click('#calDialog .dialogActions .close')
    await click('#choose')
    await page.waitForFunction(() => !document.getElementById('calibrate').disabled)
    await enterCalibration()
    await page.setViewportSize({ width: 1024, height: 680 })
    await preview()
    await click('#calConfirmed')
    assert(await page.locator('#calTable').evaluate((d) => d.scrollHeight > d.clientHeight))
    assert(await page.locator('#calDialog').evaluate((d) => d.scrollWidth === d.clientWidth && d.scrollHeight === d.clientHeight))
    await snap('cal-compact')
    await change(() => click('#calApply'))
    assert(await page.isHidden('#calDialog'))
    assert(await page.isHidden('#audioDialog'))
    assert.equal(project.azimuth_deg, 0)
    assert.equal(project.elevation_deg, 0)
    assert.deepEqual(project.elements, calibration.design.elements)
    await change(() => click('[data-command="undo"]'))
    assert.deepEqual(project, beforeCalibration)
    await page.setViewportSize({ width: 1440, height: 900 })
    await click('#record')
    await click('#choose')
    await page.waitForFunction(() => !document.getElementById('steer').disabled)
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
    const withModel = project
    await click('#pcbImport')
    await visible('#pcbDialog')
    assert.equal(await page.isDisabled('#pcbApply'), true)
    await snap('pcb-select')
    await click('#pcbChoose')
    await visible('#pcbReview')
    assert.equal(JSON.parse(pcbRequests.at(-1)).channels, null)
    assert.equal(project, withModel)
    assert.equal(await page.locator('#pcbRows tr').count(), 6)
    assert.match(await page.textContent('#pcbMeta'), /PCB #8.*1\.6 mm.*MIC7/)
    assert.match(await page.textContent('#pcbIdentity'), /UI-TEST.*公共库 #1/)
    assert.match(await page.textContent('#pcbRows tr:first-child'), /MIC4.*顶面/)
    assert.match(await page.textContent('#pcbRows tr:nth-child(3)'), /MIC6.*底面.*-1\.6/)
    assert(await page.isDisabled('[aria-label="上移 MIC4"]'))
    assert(await page.isDisabled('[aria-label="下移 MIC5"]'))
    await snap('pcb-review')
    await click('#pcbConfirmed')
    assert(await page.isEnabled('#pcbApply'))
    await click('[aria-label="下移 MIC4"]')
    assert.equal(await page.isChecked('#pcbConfirmed'), false)
    assert(await page.isDisabled('#pcbApply'))
    assert.match(await page.textContent('#pcbRows tr:first-child'), /MIC2/)
    await click('#pcbConfirmed')
    pcbFile = null
    await click('#pcbChoose')
    await page.waitForFunction(() => !document.getElementById('pcbChoose').disabled)
    assert(await page.isHidden('#pcbReview'))
    assert(await page.isDisabled('#pcbApply'))
    assert.equal(await page.locator('#pcbRows tr').count(), 0)
    for (const text of [
      JSON.stringify({ ...board, library_revision: 2 }),
      JSON.stringify({ ...board, placements: [board.placements[0], board.placements[0]] }),
      JSON.stringify({ ...board, placements: [] }),
      JSON.stringify(board).replace('"revision":8', '"revision":1,"revision":8'),
      JSON.stringify(board).replace('"revision":8', '"revision":9007199254740993'),
    ]) {
      pcbFile = text
      await click('#pcbChoose')
      await visible('#pcbError')
      assert(pcbRequests.at(-1).includes(text))
      assert(await page.isDisabled('#pcbApply'))
      assert.equal(project, withModel)
    }
    await snap('pcb-error')
    pcbFile = JSON.stringify(board)
    await page.setViewportSize({ width: 1024, height: 680 })
    await click('#pcbChoose')
    await visible('#pcbReview')
    await click('[aria-label="上移 MIC2"]')
    await click('#pcbConfirmed')
    assert(await page.locator('#pcbDialog').evaluate((d) => d.scrollWidth === d.clientWidth && d.scrollHeight === d.clientHeight))
    assert(await page.locator('#pcbTable').evaluate((d) => d.scrollHeight > d.clientHeight))
    await snap('pcb-compact')
    await change(() => click('#pcbApply'))
    const order = ['MIC2', 'MIC4', 'MIC6', 'MIC3', 'MIC1', 'MIC5']
    assert.deepEqual(JSON.parse(pcbRequests.at(-1)).channels, order)
    assert.deepEqual(project.pcb.channels, order)
    assert.deepEqual(project.pcb.board, board)
    assert.deepEqual(project.elements.map((e) => e.id), order)
    assert.equal(project.azimuth_deg, 37)
    assert.equal(report.pcb_matches, true)
    assert.match(await page.textContent('#pcbSource'), /6 声道 · 顺序按 WAV/)
    await page.setViewportSize({ width: 1440, height: 900 })
    await snap('pcb-applied')
    await page.locator('#channels tr').first().click()
    await page.locator('#xyz input').nth(2).fill('2')
    await change(() => click('#applyChannel'))
    assert.equal(report.pcb_matches, false)
    assert.match(await page.textContent('#pcbSource'), /已修改/)
    await change(() => click('[data-command="undo"]'))
    assert.equal(report.pcb_matches, true)
    for (const action of ['import', 'ideal']) {
      await click('#model')
      await change(() => click('#' + action))
      assert(!project.pcb)
      assert(await page.isHidden('#pcbSource'))
      await change(() => click('[data-command="undo"]'))
      assert.equal(report.pcb_matches, true)
    }
    await change(() => click('[data-command="undo"]'))
    assert.deepEqual(project, withModel)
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
    // Replacing a recording must clear both controls on cancel or bad input.
    await click('#record')
    await click('#choose')
    await page.waitForFunction(() => !document.getElementById('steer').disabled)
    cancelAudio = true
    await click('#choose')
    await page.waitForFunction(() => !document.getElementById('choose').disabled)
    assert.equal(await page.isDisabled('#beam'), true)
    assert.equal(await page.isDisabled('#steer'), true)
    assert(await page.isDisabled('#calibrate'))
    assert.equal(await page.textContent('#doa'), '—')
    cancelAudio = false
    await click('#choose')
    await page.waitForFunction(() => !document.getElementById('beam').disabled)
    fs.writeFileSync(wav, 'not audio')
    await click('#choose')
    await visible('#notice')
    assert.match(await page.textContent('#noticeTitle'), /无法读取录音/)
    await click('#noticeOK')
    assert.equal(await page.isDisabled('#beam'), true)
    assert.equal(await page.isDisabled('#steer'), true)
    assert.equal(await page.textContent('#audioFile'), '尚未选择录音')
    await click('#audioDialog .close')

    const vertical = {
      ...fixture,
      name: '六麦竖直阵列',
      elevation_deg: 90,
      elements: fixture.elements.map((e, i) => ({ ...e, position_mm: [0, 0, 10 * i] })),
    }
    recording(vertical)
    fs.unlinkSync(out)
    await change(() => page.evaluate((p) => window.arraycraftOpen(JSON.stringify(p), 'v.arraycraft'), vertical))
    await click('#record')
    await click('#choose')
    await page.waitForFunction(() => !document.getElementById('beam').disabled)
    assert.equal(await page.isDisabled('#steer'), true)
    assert.equal(await page.textContent('#doa'), '无法定位')
    assert.match(await page.textContent('#micInfo'), /俯仰 90°/)
    assert.match(await page.textContent('#micInfo'), /水平麦克风对/)
    assert.equal(location.beam, null)
    assert.equal(location.azimuth_deg, undefined)
    await click('#spatial')
    await click('#spatialRun')
    await visible('#spatialError')
    assert(await page.isDisabled('#spatialApply'))
    fs.unlinkSync(adaptive)
    await click('#spatialBeam')
    await page.waitForSelector('#spatialStatus:text("已导出")')
    assert.equal(adaptiveReport.elevation_deg, 90)
    assert.equal(adaptiveReport.azimuth_deg, vertical.azimuth_deg)
    assert.deepEqual(project, vertical)
    await click(spatialClose)
    await click('#beam')
    await page.waitForFunction(() => document.getElementById('audioMeta').textContent.includes('已导出'))
    assert.equal(beam.beam.elevation_deg, 90)
    assert.equal(beam.beam.clipped_samples, 0)
    assert.equal(fs.readFileSync(out).readUInt16LE(22), 1)
    await snap('vertical')
    await click('#audioDialog .close')
    const verificationDemo = process.env.ARRAYCRAFT_VERIFICATION_DEMO
    if (verificationDemo) {
      const design = fs.readFileSync(path.join(verificationDemo, 'Before.arraycraft'), 'utf8')
      const request = JSON.parse(fs.readFileSync(path.join(verificationDemo, 'Request.json'), 'utf8'))
      const expected = JSON.parse(fs.readFileSync(path.join(verificationDemo, 'Verification.json'), 'utf8'))
      await change(() => page.evaluate((text) => window.arraycraftOpen(text, 'Before.arraycraft'), design))
      wav = path.join(verificationDemo, expected.calibration_name)
      await click('#record')
      await click('#choose')
      await page.waitForFunction(() => !document.getElementById('calibrate').disabled)
      await enterCalibration()
      await click('#calPreview')
      await visible('#calVerify')
      await click('#calVerify')
      await openTrials(expected.rows.map((r) => path.join(verificationDemo, r.name)))
      for (const [i, degrees] of request.bearings_deg.entries()) await bearing(i).fill(String(degrees))
      await page.selectOption('#verifySource', request.source)
      await page.fill('#verifyLimit', String(request.limit_deg))
      if (request.design.pcb) {
        assert(await page.isChecked('#verifyCheck'))
        await page.setViewportSize({ width: 1024, height: 680 })
        await snap('verify-pcb-default')
        for (const role of ['placement', 'microphone', 'capture']) {
          const selector = '#verifyInputs [data-role="' + role + '"]'
          await click(selector)
          await visible(selector + '[title$=".json"]')
        }
        await click('#verifyConfirmed')
        await verify('pass')
        const checked = JSON.parse(fs.readFileSync(path.join(verificationDemo, 'Checked.json'), 'utf8'))
        assert.deepEqual(verification, checked)
        assert(await page.locator('#verifyScope').evaluate((scope) =>
          scope.getBoundingClientRect().bottom <= scope.closest('section').getBoundingClientRect().bottom + 1,
        ))
        await snap('verify-pcb-checked')
        await click('#verifyCheck')
        assert(await page.isDisabled('#verifySave'))
        assert(!(await page.isChecked('#verifyConfirmed')))
        await page.setViewportSize({ width: 1440, height: 900 })
      }
      await click('#verifyConfirmed')
      await verify('pass')
      assert.deepEqual(verification, expected)
      await snap('verify-pcb')
      await click('#verifySave')
      await page.waitForSelector('#verifyStatus:text("已导出")')
      await click(backToCal)
      await click('#calDialog .dialogActions .close')
      await click('#audioDialog .close')
    }
    const demo = process.env.ARRAYCRAFT_SPATIAL_DEMO
    if (demo) {
      const design = fs.readFileSync(path.join(demo, 'Array.arraycraft'), 'utf8')
      await change(() => page.evaluate((text) => window.arraycraftOpen(text, 'Array.arraycraft'), design))
      wav = path.join(dir, 'Mixture.wav')
      fs.copyFileSync(path.join(demo, 'Mixture.wav'), wav)
      await click('#record')
      await click('#choose')
      await page.waitForFunction(() => !document.getElementById('spatial').disabled)
      await click('#spatial')
      for (const method of ['mvdr', 'music']) {
        if (method === 'music') await click('#spatialMusic')
        await click('#spatialRun')
        await page.waitForSelector('#spatialReview:visible, #spatialError:visible')
        assert(await page.isVisible('#spatialReview'), await page.textContent('#spatialError'))
        const peaks = spatialReport.peaks.map((p) => p.azimuth_deg)
        assert.deepEqual(peaks.slice().sort((a, b) => a - b), [37, 121])
        assert.equal(await page.locator('#spatialTargets label').count(), 3)
        await page.locator('#spatialTargets label').nth(1 + peaks.indexOf(37)).click()
        await canvas('spatialPlot')
        await snap('spatial-dual-' + method)
      }
      fs.unlinkSync(adaptive)
      await click('#spatialBeam')
      await page.waitForSelector('#spatialStatus:text("已导出")')
      assert.deepEqual(fs.readFileSync(adaptive), fs.readFileSync(path.join(demo, 'MVDR-37.wav')))
      await snap('spatial-dual-export')
    }
    if (process.env.ARRAYCRAFT_TEST_TRANSLATIONS === '1')
      await require('./locale.cjs').checkIdentifiers(page, fixture, profile)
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
