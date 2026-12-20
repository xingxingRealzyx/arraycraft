// Run after cargo build --release --locked. This test drives the actual offline workbench.
const assert = require('node:assert/strict')
const { execFileSync } = require('node:child_process')
const path = require('node:path')
const { pathToFileURL } = require('node:url')
const { chromium } = require('playwright')

const root = path.resolve(__dirname, '..')
const uri = pathToFileURL(path.join(root, 'ui/index.html')).href
const cli = path.join(root, 'target/release/arraycraft')
const key = 'arraycraft.appearance.v1'

async function test(browser) {
  const errors = []
  const page = await browser.newPage({
    colorScheme: 'dark',
    viewport: { width: 1440, height: 900 },
  })
  page.setDefaultTimeout(5000)
  page.on('pageerror', (e) => errors.push(e.message))
  page.on('console', (msg) => {
    if (msg.type() === 'error') errors.push(msg.text())
  })
  const calls = []
  await page.exposeFunction('testBridge', ({ action, id, text }) => {
    if (['ready', 'dirty'].includes(action)) return
    calls.push(action)
    assert(['example', 'analyze'].includes(action), action)
    const args = action === 'example' ? [action] : [action, '-']
    const result = execFileSync(cli, args, { input: text, encoding: 'utf8', maxBuffer: 32 << 20 })
    return { id, ok: true, text: result, name: '', canceled: false }
  })
  await page.addInitScript(() => {
    const postMessage = async (message) => {
      const response = await window.testBridge(message)
      if (response) window.arraycraftReceive(response)
    }
    window.webkit = { messageHandlers: { arraycraft: { postMessage } } }
  })
  const ready = () => page.waitForSelector('body[data-state="ready"]')
  const snap = async (name) => {
    if (process.env.ARRAYCRAFT_APPEARANCE_DIR)
      await page.screenshot({
        path: path.join(process.env.ARRAYCRAFT_APPEARANCE_DIR, name + '.png'),
      })
  }
  const choose = (kind, value) => page.click('[data-appearance-' + kind + '="' + value + '"]')
  const check = async (theme, language, resolved) => {
    await page.waitForSelector('html[lang="' + language + '"][data-theme="' + resolved + '"]')
    assert.equal(
      await page
        .locator('[data-appearance-theme][aria-pressed=true]')
        .getAttribute('data-appearance-theme'),
      theme,
    )
    assert.equal(
      await page
        .locator('[data-appearance-language][aria-pressed=true]')
        .getAttribute('data-appearance-language'),
      language.slice(0, 2),
    )
    const layout = await page.evaluate(() => {
      const widths = ['body', 'header', '#appearanceDialog', '.tabs', '.canvasTools']
      return widths.filter((s) => {
        const el = document.querySelector(s)
        return !el || (el.clientWidth && el.scrollWidth > el.clientWidth + 1)
      })
    })
    assert.deepEqual(layout, [])
    assert.equal(
      await page.evaluate(() => getComputedStyle(document.body).backgroundColor),
      resolved === 'dark' ? 'rgb(25, 37, 55)' : 'rgb(255, 255, 255)',
    )
  }
  const chart = () => page.locator('#polar').evaluate((c) => c.toDataURL())
  await page.goto(uri)
  await ready()
  await check('system', 'zh-CN', 'dark')
  assert.equal(await page.evaluate((k) => localStorage.getItem(k), key), null)
  const name = '阵列 A · Design 01'
  await page.fill('#name', name)
  await page.locator('#name').blur()
  await ready()
  assert(await page.isVisible('#changed'))
  const before = [...calls]
  await snap('zh-dark')
  await page.click('#appearanceOpen')
  const dark = await chart()
  await page.emulateMedia({ colorScheme: 'light' })
  await check('system', 'zh-CN', 'light')
  await snap('zh-picker')
  const updated = (await chart()) !== dark
  await page.keyboard.press('Escape')
  await snap('zh-light')
  await page.keyboard.press('Control+,')
  await page.waitForSelector('#appearanceDialog[open]')
  for (const [lang, code] of [
    ['zh-CN', 'zh'],
    ['en', 'en'],
  ]) {
    await choose('language', code)
    for (const scheme of ['light', 'dark', 'system']) {
      await choose('theme', scheme)
      for (const os of ['dark', 'light']) {
        await page.emulateMedia({ colorScheme: os })
        await check(scheme, lang, scheme === 'system' ? os : scheme)
      }
    }
  }
  await choose('theme', 'dark')
  await snap('en-picker')
  await page.click('#appearanceClose')
  await snap('en-dark')
  await page.setViewportSize({ width: 1024, height: 680 })
  await snap('en-compact')
  await check('dark', 'en', 'dark')
  assert.equal(await page.inputValue('#name'), name)
  assert(await page.isVisible('#changed'))
  assert.deepEqual(calls, before, 'Changing preferences must not launch the solver')
  assert.deepEqual(await page.evaluate((k) => JSON.parse(localStorage.getItem(k)), key), {
    theme: 'dark',
    language: 'en',
  })
  await page.reload()
  await ready()
  await check('dark', 'en', 'dark')
  assert(!(await page.isVisible('#changed')))
  await page.evaluate((k) => localStorage.setItem(k, '{'), key)
  await page.reload()
  await ready()
  await check('system', 'zh-CN', 'light')
  await snap('zh-compact')
  await page.evaluate(() => {
    Storage.prototype.setItem = () => {
      throw Error('denied')
    }
  })
  await page.click('#appearanceOpen')
  await choose('language', 'en')
  assert.match(await page.textContent('#appearanceNote'), /session/)
  await check('system', 'en', 'light')
  assert.deepEqual(errors, [])
  assert(updated, 'Canvas must repaint even when a dialog is open')
  assert.equal(await page.textContent('[data-command="save"]'), 'Save')
  console.log(
    'PASS ArrayCraft themes, languages, live plots, persistence, project state and compact layout',
  )
}
;(async () => {
  const browser = await chromium.launch({ executablePath: process.env.ARRAYCRAFT_CHROMIUM })
  try {
    await test(browser)
  } finally {
    await browser.close()
  }
})().catch((error) => {
  console.error(error)
  process.exitCode = 1
})
