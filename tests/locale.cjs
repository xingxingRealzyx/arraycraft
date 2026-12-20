// Test localization in real dialogs, including stages with an active recording.
// Run ARRAYCRAFT_TEST_TRANSLATIONS=1 node tests/ui.cjs to check every workflow.
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const root = path.resolve(__dirname, '..')

function diagnostics() {
  // Keep UI coverage in sync with new Rust validation messages, including those
  // that only occur on malformed or unsupported inputs. Preserve formatted data.
  const src = path.join(root, 'src')
  const samples = []
  for (const file of fs.readdirSync(src, { recursive: true })) {
    if (!file.endsWith('.rs')) continue
    const code = fs.readFileSync(path.join(src, file), 'utf8')
    for (const [, msg] of code.matchAll(/"([^"\n]*\p{Script=Han}[^"\n]*)"/gu)) {
      samples.push(
        msg
          .replaceAll('{band}', '扫描范围')
          .replaceAll('{detail}', '，更接近 M2 的位置')
          .replace(/\{[^}]*\}/g, '3'),
      )
    }
  }
  samples.push(
    '校准录音 · M4 · 无法识别互相关主峰',
    '验证录音 1 · input.wav · M4 含有削波样本，请降低录音增益后重新录制',
    '读取阵列请求失败 · 辐射模型名称重复 at line 1 column 2。读取单端口复场失败 · missing field',
    '工程　23° / 0°',
    '俯仰 90°　·　极点无方位',
    '单端口　·　1 阵元　·　1 W 入射　·　5 GHz　·　3,000 个方向采样',
    '已导出 foo.wav　·　2° / 0°　·　5 个削波样本',
    '录音包含非有限数值。仍可按工程目标导出。',
    '输入已更改，请重新复验。开始前请核对全部 WAV 声道顺序。',
    '校准前方位 3°，环形误差 1°',
  )
  return samples
}

const messages = diagnostics()

async function checkLocale(page, name) {
  const result = await page.evaluate(
    (examples) => {
      const before = {
        edited: document.body.dataset.state,
        project: JSON.stringify(project),
        values: [...document.querySelectorAll('input,select')].map((el) => [el.value, el.checked]),
        recording,
        text: document.body.textContent,
      }
      const switchTo = (lang) => {
        document.documentElement.lang = lang
        window.dispatchEvent(
          new CustomEvent('appearancechange', {
            detail: {
              language: lang.slice(0, 2),
              resolved: document.documentElement.dataset.theme,
            },
          }),
        )
      }
      const missing = new Set()
      const check = (s) => {
        if (/\p{Script=Han}/u.test(s)) missing.add(s.trim())
      }
      const draw = CanvasRenderingContext2D.prototype.fillText
      CanvasRenderingContext2D.prototype.fillText = function (text, ...args) {
        check(String(text))
        draw.call(this, text, ...args)
      }
      switchTo('en')
      CanvasRenderingContext2D.prototype.fillText = draw
      for (const s of examples) check(locale.tr(s))
      for (const el of document.body.querySelectorAll('*')) {
        if (el.closest('script,#appearanceOpen,#appearanceDialog')) continue
        for (const node of el.childNodes)
          if (node.nodeType === Node.TEXT_NODE) check(node.textContent)
        for (const attr of ['aria-label', 'title', 'placeholder'])
          check(el.getAttribute(attr) || '')
      }
      const layout = [
        ...document.querySelectorAll(
          'dialog[open] button, dialog[open], dialog[open] label, header, .tabs, .canvasTools, #settings label, #settings button,#results label',
        ),
      ]
        .filter((el) => el.clientWidth > 0 && el.scrollWidth > el.clientWidth + 2)
        .map((el) => [el.id || el.textContent.slice(0, 30), el.scrollWidth - el.clientWidth])
      const channel = '通道'
      const preserved =
        locale.tr(locale.literal(channel)) === channel &&
        locale.tr('编辑 ' + channel) === 'Edit ' + channel &&
        locale.tr('已导出 工程.wav') === 'Exported 工程.wav' &&
        locale.tr('验证录音 1 · 样本.wav · 无法识别互相关主峰').includes('样本.wav')
      const englishName = document.getElementById('name').value
      switchTo('zh-CN')
      const stable =
        before.edited === document.body.dataset.state &&
        before.project === JSON.stringify(project) &&
        before.recording === recording &&
        before.text === document.body.textContent &&
        JSON.stringify(before.values) ===
          JSON.stringify(
            [...document.querySelectorAll('input,select')].map((el) => [el.value, el.checked]),
          )
      return { missing: [...missing], stable, preserved, englishName, layout }
    },
    name.startsWith('home-') ? messages : [],
  )
  assert.deepEqual(result.layout, [], 'Clipped translated control in ' + name)
  assert.deepEqual(
    result.missing,
    [],
    'Untranslated UI or diagnostic in ' + name + ': ' + result.missing.join(' | '),
  )
  assert(result.stable, 'Locale round-trip changed state in ' + name)
  assert(result.preserved, 'A user identifier changed in ' + name)
  if (name.startsWith('home-')) assert.equal(result.englishName, 'Six-mic ring')
  if (process.env.ARRAYCRAFT_LOCALE_DIR) {
    const show = (lang) =>
      page.evaluate((lang) => {
        document.documentElement.lang = lang
        window.dispatchEvent(
          new CustomEvent('appearancechange', {
            detail: {
              language: lang.slice(0, 2),
              resolved: document.documentElement.dataset.theme,
            },
          }),
        )
      }, lang)
    await show('en')
    await page.screenshot({ path: path.join(process.env.ARRAYCRAFT_LOCALE_DIR, name + '-en.png') })
    await show('zh-CN')
  }
}
// Deliberately reuse dictionary labels as user data. The built-in example
// and an imported project with the same name must remain distinguishable.
async function checkIdentifiers(page, fixture, profile) {
  const design = structuredClone(fixture)
  design.elements[0].id = '通道'
  design.microphone = {
    ...profile,
    pattern: 'omni',
    mpn: '理想全向麦克风',
    source: '分析完成',
    part_id: '波束指向',
  }
  await page.evaluate(async (p) => {
    for (const d of document.querySelectorAll('dialog[open]')) d.close()
    await window.arraycraftOpen(JSON.stringify(p), '六麦环形阵列.arraycraft')
  }, design)
  await page.click('#appearanceOpen')
  await page.click('[data-appearance-language=en]')
  await page.click('#appearanceClose')
  assert.equal(await page.inputValue('#name'), '六麦环形阵列')
  assert.equal(await page.textContent('#modelName'), '理想全向麦克风')
  assert.equal(await page.textContent('#channels tr:first-child td:first-child'), '通道')
  assert.equal(await page.getAttribute('#channels button', 'title'), 'Edit 通道')
  await page.click('#model')
  assert.equal(await page.textContent('#modelInfo'), 'Current model · 理想全向麦克风')
  assert.match(await page.textContent('#modelOrigin'), /^分析完成\nRevision 1 · 波束指向/)
  await page.locator('#modelDialog .close').first().click()
  await page.fill('#name', '通道')
  await page.evaluate(() => {
    document.documentElement.lang = 'zh-CN'
    window.dispatchEvent(new CustomEvent('appearancechange'))
  })
  assert.equal(await page.inputValue('#name'), '通道')
  assert.equal(await page.evaluate(() => project.name), '六麦环形阵列')
}
module.exports = { checkLocale, checkIdentifiers }
