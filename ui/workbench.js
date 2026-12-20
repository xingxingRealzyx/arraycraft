'use strict'
const $ = (id) => document.getElementById(id)
const all = (selector) => Array.from(document.querySelectorAll(selector))
const write = (id, value) => {
  locale.text($(id), value)
}
const json = JSON.stringify
const clone = (obj) => JSON.parse(json(obj))
const icons = {
  plus: 'M3 12h18M12 3v18',
  minus: 'M3 12h18',
  close: 'M5 5l14 14M5 19L19 5',
  open: 'M2 18V5h7l2 3h8v3M2 19l4-8h16l-4 8z',
  save: 'M3 3h14l4 4v14H3zM7 3v7h9V3M7 21v-7h10v7',
  undo: 'M9 5 3 11l6 6M3 11h12a5 5 0 0 1 0 10h-4',
  fit: 'M3 9V3h6m6 0h6v6m0 6v6h-6m-6 0H3v-6',
  export: 'M12 2v13m-6-6 6 6 6-6M3 14v6h18v-6',
  audio: 'M2 10v4m5-8v12M12 2v20M17 6v12M22 10v4',
  antenna: 'M12 10v11M6 20l6-9 6 9M6 3Q0 8 6 14M18 3q6 5 0 11M9 6q-3 2 0 5M15 6q3 2 0 5',
  edit: 'M3 21l1-5L17 3l4 4L8 20zM15 5l4 4',
}
function icon(name) {
  return (
    '<svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="' +
    icons[name] +
    '"/></svg>'
  )
}
for (const el of all('[data-icon]')) el.insertAdjacentHTML('afterbegin', icon(el.dataset.icon))
const marks = {
  line: [
    [2, 12],
    [10, 12],
    [18, 12],
    [26, 12],
  ],
  ring: [
    [4, 12],
    [9, 3],
    [19, 3],
    [24, 12],
    [19, 21],
    [9, 21],
  ],
  grid: [
    [4, 7],
    [14, 7],
    [24, 7],
    [4, 17],
    [14, 17],
    [24, 17],
  ],
  custom: [
    [4, 6],
    [5, 19],
    [14, 12],
    [22, 4],
    [24, 18],
  ],
}
for (const el of all('[data-shape]')) {
  const circles = marks[el.dataset.shape].map(
    ([x, y]) => '<circle cx="' + x + '" cy="' + y + '" r="2.3"/>',
  )
  el.insertAdjacentHTML(
    'afterbegin',
    '<svg viewBox="0 0 28 24" aria-hidden="true" fill="currentColor">' + circles.join('') + '</svg>',
  )
}

const pending = new Map()
let serial = 0
const post = (data) => window.webkit.messageHandlers.arraycraft.postMessage(data)
function call(action, text = '', kind = '') {
  const id = ++serial
  return new Promise((resolve, reject) => {
    pending.set(id, { resolve, reject })
    post({ id, action, text, kind })
  })
}
window.arraycraftReceive = (reply) => {
  const task = pending.get(reply.id)
  if (!task) return
  pending.delete(reply.id)
  if (reply.canceled) task.resolve(null)
  else if (reply.ok) task.resolve(reply)
  else task.reject(new Error(reply.text))
}
for (const button of all('.close')) button.onclick = () => button.closest('dialog').close()
function notice(message, title = '分析提示', confirm = false) {
  const d = $('notice')
  if (d.open) return Promise.resolve(false)
  write('noticeTitle', title)
  write('message', message)
  $('noticeCancel').hidden = !confirm
  write('noticeOK', confirm ? '继续' : '确定')
  // The close event is queued and may arrive after another prompt has opened.
  return new Promise((resolve) => {
    const done = (value) => {
      d.close()
      resolve(value)
    }
    $('noticeOK').onclick = () => done(true)
    for (const b of d.querySelectorAll('.close')) b.onclick = () => done(false)
    d.oncancel = (event) => {
      event.preventDefault()
      done(false)
    }
    d.showModal()
  })
}

let project,
  report,
  shape,
  saved,
  recording,
  revision = 0,
  dirty = false
let analysis, editing, usingExampleName = true
const draftFields = new Set()
const undoStack = []
const saveButton = document.querySelector('[data-command=save]')
const undoButton = document.querySelector('[data-command=undo]')
const ready = () => document.body.dataset.state === 'ready'
function markDirty(value) {
  dirty = value
  $('changed').hidden = !dirty
  post({ action: 'dirty', text: value ? '1' : '0' })
}
function status(state, msg = '') {
  document.body.dataset.state = state
  const warnings = report?.warnings || []
  const ok = ready()
  document.querySelector('footer').className = ok
    ? warnings.length
      ? 'warn'
      : ''
    : state === 'error'
      ? 'error'
      : ''
  write(
    'status',
    ok
      ? warnings.length
        ? warnings.length + ' 项提示'
        : '分析完成'
      : state === 'error'
        ? '请检查参数'
        : '正在分析',
  )
  locale.attr($('status'), 'title', msg || warnings.join('\n') || '查看分析信息')
  write(
    'detail',
    msg ||
      (ok
        ? project.elements.length +
          ' 通道 / ' +
          hz(project.sample_rate_hz) +
          ' / ' +
          (project.focus_mm ? '近场聚焦' : '远场真延时')
        : ''),
  )
  for (const el of [saveButton, $('export'), $('record'), $('model'), $('add')]) el.disabled = !ok
  $('pcbImport').disabled = !ok || !project?.microphone
  undoButton.disabled = !project || (!undoStack.length && ok)
  if (ok) $('add').disabled = project.elements.length >= 256
  if (!ok) showMenu(false)
}
$('status').onclick = () =>
  notice(
    ready()
      ? [
          ...report.warnings,
          '当前为均匀介质模型，未计算反射、遮挡与互耦。',
          '分析指纹 SHA-256  ' + report.project_sha256,
        ].join('\n\n')
      : locale.source($('detail')),
  )
const hz = (value) => (value >= 1000 ? +(value / 1000).toFixed(3) + ' kHz' : +value.toFixed(3) + ' Hz')
const defaults = { axis: [1, 0, 0], pattern: 'omni', gain_db: 0, phase_deg: 0, delay_us: 0, weight: 1 }
function infer(elements) {
  const p = elements.map((e) => e.position_mm)
  const n = p.length,
    r = p[0][0]
  const matches = (fn) => p.every((v, i) => v.every((x, k) => Math.abs(x - fn(i)[k]) < 1e-7))
  if (
    r > 0 &&
    matches((i) => [r * Math.cos((i * 2 * Math.PI) / n), r * Math.sin((i * 2 * Math.PI) / n), 0])
  )
    return { kind: 'ring', radius_mm: r }
  if (n < 2) return { kind: 'custom' }
  const step = p[1][1] - p[0][1]
  if (step > 0 && matches((i) => [0, (i - (n - 1) / 2) * step, 0]))
    return { kind: 'line', spacing_mm: step }
  const cols = p.filter((v) => v[1] === p[0][1]).length,
    rows = n / cols,
    s = p[1][0] - p[0][0]
  if (
    s > 0 &&
    Number.isInteger(rows) &&
    matches((i) => [((i % cols) - (cols - 1) / 2) * s, (Math.floor(i / cols) - (rows - 1) / 2) * s, 0])
  )
    return { kind: 'grid', rows, cols, spacing_mm: s }
  return { kind: 'custom' }
}

// Only the newest successful analysis can replace the displayed project.
// A rejected edit is recoverable without adding a bad design to the undo stack.
function update(make, mode, dialog) {
  analysis = analyze(make, mode, dialog)
  return analysis
}
// Preserve board identity across JSON save/reload. Rust validates the original bytes first.
function checkBoardIntegers(board) {
  const integers = [board.revision, board.thickness_nm, board.library_revision ?? 0]
  for (const placement of board.placements)
    integers.push(...placement.origin_nm, placement.rotation_deg)
  if (!integers.every(Number.isSafeInteger))
    throw new Error('PCB 数据超出界面可精确保存的整数范围。')
}
async function analyze(make, mode = 'edit', dialog = null) {
  const rev = ++revision
  status('busy')
  try {
    const next = await make()
    if (rev !== revision) return
    // Send imports verbatim so duplicate keys cannot disappear in a JS round trip.
    const evaluation = JSON.parse((await call('analyze', next.raw ?? json(next.p))).text)
    if (rev !== revision) return
    const p = next.raw == null ? next.p : JSON.parse(next.raw)
    if (p.microphone && !Number.isSafeInteger(p.microphone.library_revision))
      throw new Error('库修订号超出界面可精确保存的整数范围')
    if (p.pcb) checkBoardIntegers(p.pcb.board)
    p.focus_mm ??= null
    p.elements = p.elements.map((e) => ({ ...defaults, ...e }))
    if (mode === 'load') {
      usingExampleName = next.example
      saved = json(p)
      undoStack.length = 0
    } else if (mode === 'undo') usingExampleName = undoStack.pop().usingExampleName
    else if (mode === 'edit' && project) {
      undoStack.push({ p: project, layout: shape, usingExampleName })
      if (p.name !== project.name || draftFields.has('name')) usingExampleName = false
      if (undoStack.length > 32) undoStack.shift()
    }
    if (
      mode === 'load' ||
      !project ||
      json(project.elements) !== json(p.elements) ||
      p.sample_rate_hz !== project.sample_rate_hz ||
      p.speed_m_s !== project.speed_m_s
    )
      recording = null
    project = p
    shape = next.layout || infer(p.elements)
    report = evaluation
    if (dialog) dialog.close()
    render()
    markDirty(json(project) !== saved)
    status('ready')
    if (mode === 'load' || dialog === $('pcbDialog')) plots.fit()
  } catch (e) {
    if (rev !== revision) return
    if ((mode === 'load' || dialog) && project) {
      render()
      status('ready')
      notice(e.message, mode === 'load' ? '无法打开工程' : '无法应用修改')
    } else {
      status('error', e.message)
      if (project) markDirty(true)
    }
  }
}
const change = (props, layout = shape, dialog) =>
  update(() => ({ p: { ...project, ...props }, layout }), 'edit', dialog)
const settings = ['speed_m_s', 'sample_rate_hz', 'azimuth_deg', 'elevation_deg', 'frequency_hz']
function sliderRange() {
  const max = project.sample_rate_hz / 2
  return [Math.min(100, max / 10), max]
}
// Only the bundled example has a localized display name. Imported and edited
// names stay literal, even when identical to a label in the dictionary.
function displayName() {
  if (!usingExampleName) return project.name
  return locale.tr(project?.name ?? $('name').defaultValue)
}
window.addEventListener('appearancechange', () => {
  if (usingExampleName && !draftFields.has('name') && $('name').value !== displayName())
    $('name').value = displayName()
  plots.redraw()
})
$('name').value = displayName()
function render() {
  draftFields.clear()
  editing = null
  $('name').value = displayName()
  for (const id of settings) $(id).value = project[id]
  $('count').value = project.elements.length
  for (const [key, value] of Object.entries(shape)) if (key !== 'kind') $(key).value = value
  const kind = shape.kind
  for (const el of all('[data-shape]')) el.classList.toggle('on', el.dataset.shape === kind)
  $('amount').hidden = !['line', 'ring'].includes(kind)
  $('spacing').hidden = !['line', 'grid'].includes(kind)
  $('radius').hidden = kind !== 'ring'
  $('gridShape').hidden = kind !== 'grid'
  $('customHint').hidden = kind !== 'custom'
  const near = project.focus_mm != null
  $('near').classList.toggle('on', near)
  $('far').classList.toggle('on', !near)
  $('focal').hidden = !near
  if (near) $('focus_mm').value = project.focus_mm
  const [min, max] = sliderRange()
  $('freqSlider').value = (1000 * Math.log(project.frequency_hz / min)) / Math.log(max / min)
  sliderColor()
  write('minHz', hz(min))
  write('maxHz', hz(max))
  const m = project.microphone,
    response = report.common_response
  $('pcbPrerequisite').hidden = !!m
  $('pcbSource').hidden = !project.pcb
  if (project.pcb) {
    const { board, channels } = project.pcb
    const source = $('pcbSource')
    source.classList.toggle('modified', !report.pcb_matches)
    locale.text(
      source,
      'PCB #' + board.revision + ' · ' +
        (report.pcb_matches ? channels.length + ' 声道 · 顺序按 WAV' : '位置或通道顺序已修改'),
    )
    source.title = 'PCB SHA-256 ' + board.board_sha256 + '\nWAV 1…' + channels.length + ' · ' + channels.join(', ')
  }
  write(
    'modelName',
    m?.mpn
      ? locale.literal(m.mpn)
      : project.elements.every((e) => e.pattern === 'omni') ? '理想全向麦克风' : '自定义指向性',
  )
  write(
    'reference',
    m
      ? response
        ? +response.gain_db.toFixed(2) + ' dB / ' + +response.phase_deg.toFixed(2) + '°'
        : '当前频点无标定'
      : '以声孔为坐标基准',
  )
  write(
    'scope',
    (m ? { estimated: '估算模型', measured: '实测模型', vendor: '原厂模型' }[m.basis] : '理想模型') +
      '　·　无混响与互耦',
  )
  write('peak', report.peak_deg.toFixed(1) + '°')
  write('width', report.beamwidth_deg == null ? '—' : report.beamwidth_deg.toFixed(1) + '°')
  write('aperture', report.aperture_mm.toFixed(1) + ' mm')
  write('limit', report.spacing_limit_hz == null ? '—' : hz(report.spacing_limit_hz))
  rows()
  plots.render(project, report, kind)
}
function rows() {
  const tbody = $('channels'),
    delays = $('delays'),
    max = Math.max(1e-12, ...report.delays_us)
  tbody.replaceChildren()
  delays.replaceChildren()
  project.elements.forEach((e, i) => {
    const tr = tbody.insertRow(),
      us = report.delays_us[i]
    for (const v of [
      e.id,
      ...e.position_mm.map((n) => (Math.abs(n) < 0.005 ? 0 : n).toFixed(2)),
      e.gain_db.toFixed(1),
      e.weight.toFixed(2),
      us.toFixed(2),
    ])
      tr.insertCell().textContent = v
    const btn = document.createElement('button')
    btn.innerHTML = icon('edit')
    locale.attr(btn, 'title', '编辑 ' + e.id)
    tr.insertCell().append(btn)
    const row = document.createElement('button')
    row.innerHTML = '<span></span><span class="bar"><span></span></span><span></span>'
    row.firstChild.textContent = e.id
    row.children[1].firstChild.style.width = (100 * us) / max + '%'
    row.lastChild.textContent = us.toFixed(2)
    row.title = e.id + ' · ' + us.toFixed(3) + ' µs'
    delays.append(row)
    for (const el of [tr, row]) {
      el.onmouseenter = () => {
        tr.classList.add('selected')
        plots.highlight(i)
      }
      el.onmouseleave = () => {
        tr.classList.remove('selected')
        plots.highlight(-1)
      }
      el.onclick = () => edit(i)
    }
  })
}

function number(id) {
  const input = $(id)
  if (!input.validity.valid || !Number.isFinite(input.valueAsNumber))
    throw new Error('请检查输入范围和单位')
  return input.valueAsNumber
}
function uniqueElement(list, position_mm) {
  let i = list.length + 1
  while (list.some((e) => e.id.trim() === 'M' + i)) i++
  const m = project.microphone
  return {
    ...defaults,
    id: 'M' + i,
    position_mm,
    axis: m?.axis || defaults.axis,
    pattern: m?.pattern || 'omni',
  }
}
function draft() {
  const p = { ...project }
  for (const id of draftFields) {
    if (id === 'name') p.name = $('name').value.trim()
    else if (settings.includes(id) || id === 'focus_mm') p[id] = number(id)
  }
  return p
}
function redesign(kind, reset = false) {
  if (!project) return
  update(async () => {
    if (kind === 'custom') return { p: draft(), layout: { kind } }
    const keys = {
      ring: ['count', 'radius_mm'],
      line: ['count', 'spacing_mm'],
      grid: ['rows', 'cols', 'spacing_mm'],
    }[kind]
    const params = reset ? { kind: 'ring', count: 6, radius_mm: 25 } : { kind }
    if (!reset) for (const k of keys) params[k] = number(k)
    const points = JSON.parse((await call('geometry', json(params))).text)
    const elements = []
    points.forEach(({ position_mm }, i) => {
      const prior = project.elements[i]
      elements.push(prior ? { ...prior, position_mm } : uniqueElement(elements, position_mm))
    })
    return { p: { ...draft(), elements }, layout: params }
  })
}
for (const b of all('[data-shape]')) b.onclick = () => redesign(b.dataset.shape)
$('reset').onclick = () => redesign('ring', true)
for (const el of all('#settings input[type=number],#name')) {
  el.required = true
  el.oninput = () => {
    ++revision
    editing = el
    draftFields.add(el.id)
    status('busy')
    markDirty(true)
  }
  el.onkeydown = (e) => {
    if (e.key === 'Enter') el.blur()
    if (e.key === 'Escape' && project) {
      render()
      status('ready')
      markDirty(json(project) !== saved)
      el.blur()
    }
  }
  el.onchange = () => {
    if (!project) return
    editing = null
    draftFields.add(el.id)
    if (['count', 'radius_mm', 'spacing_mm', 'rows', 'cols'].some((key) => draftFields.has(key)))
      redesign(shape.kind)
    else update(() => ({ p: draft(), layout: shape }))
  }
  // A field restored to its initial value during typing can blur without a change event.
  el.onblur = () => {
    if (editing === el) el.onchange()
  }
}
$('near').onclick = () => change({ focus_mm: $('focus_mm').valueAsNumber || 500 })
$('far').onclick = () => change({ focus_mm: null })
function sliderColor() {
  $('freqSlider').style.setProperty('--position', $('freqSlider').value / 10 + '%')
}
$('freqSlider').oninput = () => {
  if (!project) return
  sliderColor()
  const [min, max] = sliderRange()
  $('frequency_hz').value = +(min * (max / min) ** ($('freqSlider').value / 1000)).toFixed(3)
  ++revision
  editing = $('freqSlider')
  draftFields.add('frequency_hz')
  status('busy')
  markDirty(true)
}
$('freqSlider').onchange = () => $('frequency_hz').onchange()
$('freqSlider').onblur = () => {
  if (editing === $('freqSlider')) $('freqSlider').onchange()
}
for (const tab of ['channelTab', 'sweepTab'])
  $(tab).onclick = () => {
    const scan = tab === 'sweepTab'
    $('sweepTab').classList.toggle('on', scan)
    $('channelTab').classList.toggle('on', !scan)
    $('tableBox').hidden = $('add').hidden = scan
    $('chartBox').hidden = $('sweepLabel').hidden = !scan
    plots.redraw()
  }

const channelFields = { gain: 'gain_db', phase: 'phase_deg', lag: 'delay_us', weight: 'weight' }
let activeChannel
for (const id of ['xyz', 'axis'])
  for (const key of ['X', 'Y', 'Z']) {
    const el = document.createElement('input')
    el.type = 'number'
    el.step = 'any'
    el.required = true
    locale.attr(el, 'aria-label', (id === 'xyz' ? '声孔坐标 ' : '指向轴 ') + key)
    $(id).append(el)
  }
function edit(i) {
  if (!ready()) return
  activeChannel = i
  const e = project.elements[i]
  write('channelTitle', '编辑通道　' + e.id)
  for (const [id, k] of Object.entries(channelFields)) $(id).value = e[k]
  for (const [id, values] of [
    ['xyz', e.position_mm],
    ['axis', e.axis],
  ])
    values.forEach((v, k) => ($(id).children[k].value = v))
  $('directivity').value = e.pattern
  $('directivity').disabled = !!project.microphone
  $('remove').disabled = project.elements.length === 1
  $('channelEditor').showModal()
}
$('edit').onsubmit = (event) => {
  event.preventDefault()
  const elements = clone(project.elements),
    e = elements[activeChannel]
  const pos = all('#xyz input').map((el) => el.valueAsNumber)
  const moved = json(pos) !== json(e.position_mm)
  e.position_mm = pos
  e.axis = all('#axis input').map((el) => el.valueAsNumber)
  e.pattern = $('directivity').value
  for (const [id, k] of Object.entries(channelFields)) e[k] = number(id)
  change({ elements }, moved ? { kind: 'custom' } : shape, $('channelEditor'))
}
$('remove').onclick = () =>
  change(
    { elements: project.elements.filter((_, i) => i !== activeChannel) },
    { kind: 'custom' },
    $('channelEditor'),
  )
$('add').onclick = async () => {
  const elements = project.elements.slice()
  const x = Math.max(...elements.map((e) => e.position_mm[0]))
  elements.push(uniqueElement(elements, [x + (report.min_spacing_mm || 20), 0, 0]))
  await change({ elements }, { kind: 'custom' })
  if (ready()) $('tableBox').scrollTop = $('tableBox').scrollHeight
}
plots.init({
  edit,
  steer(azimuth_deg) {
    if (ready()) change({ azimuth_deg })
  },
  freq(frequency_hz) {
    if (ready()) change({ frequency_hz })
  },
  move(i, x, y) {
    if (!ready()) return
    const elements = clone(project.elements)
    elements[i].position_mm.splice(0, 2, x, y)
    change({ elements }, { kind: 'custom' })
  },
})

function showMenu(visible) {
  $('exports').hidden = !visible
  $('export').setAttribute('aria-expanded', String(visible))
}
$('export').onclick = () => showMenu($('exports').hidden)
document.addEventListener('click', (e) => {
  if (!e.target.closest('.actions')) showMenu(false)
})
document.addEventListener('keydown', (e) => {
  if (e.key === 'Escape') showMenu(false)
})
function csvName(name) {
  const safe = /^[=+@-]/.test(name.trimStart()) ? "'" + name : name
  return '"' + safe.replaceAll('"', '""') + '"'
}
async function save(kind) {
  if (!ready()) return
  const current = json(project)
  let text
  try {
    switch (kind) {
      case 'project':
        text = json(project, null, 2)
        break
      case 'report':
        text = json(report, null, 2)
        break
      case 'positions':
        text = [
          'id,x_mm,y_mm,z_mm,axis_x,axis_y,axis_z,delay_us,weight',
          ...project.elements.map((e, i) =>
            [csvName(e.id), ...e.position_mm, ...e.axis, report.delays_us[i], report.weights[i]].join(
              ',',
            ),
          ),
        ].join('\r\n')
        break
      case 'pattern':
        text = [
          'cut,angle_deg,normalized_db',
          ...report.azimuth_db.map((db, i) => ['azimuth', i, db].join(',')),
          ...report.elevation_db.map((db, i) => ['elevation', i - 90, db].join(',')),
        ].join('\r\n')
        break
      case 'header':
        text = (await call('header', current)).text
        break
    }
    if ((await call('save', text, kind)) && kind === 'project') {
      saved = current
      markDirty(!ready() || json(project) !== saved)
    }
  } catch (e) {
    notice(e.message, '无法保存文件')
  } finally {
    showMenu(false)
  }
}
for (const b of all('[data-output]')) b.onclick = () => save(b.dataset.output)
async function loadFile(action, provided) {
  if (document.querySelector('dialog[open]')) return
  if (editing) editing.blur()
  if (project && !ready()) await analysis
  if (dirty && !(await notice('当前工程有尚未保存的修改，继续将放弃这些修改。', '未保存的工程', true)))
    return
  try {
    const file = provided || (await call(action))
    if (!file) return
    await update(() => ({ raw: file.text, example: action === 'example' }), 'load')
  } catch (e) {
    notice(e.message, '无法打开工程')
  }
}
window.arraycraftOpen = async (text, name) => {
  let dialog
  while ((dialog = document.querySelector('dialog[open]'))) {
    await new Promise((resolve) => dialog.addEventListener('close', resolve, { once: true }))
  }
  await loadFile('open', { text, name })
}
window.arraycraftCommand = async (action) => {
  if (document.querySelector('dialog[open]')) return
  if (action === 'save') {
    if (editing) editing.blur()
    if (!ready()) await analysis
    save('project')
  } else if (action === 'open' || action === 'new') loadFile(action === 'open' ? 'open' : 'example')
  else if (action === 'undo' && project) {
    if (!ready()) update(() => ({ p: project, layout: shape }), 'revert')
    else if (undoStack.length) update(() => undoStack.at(-1), 'undo')
  }
}
for (const b of all('[data-command]')) b.onclick = () => window.arraycraftCommand(b.dataset.command)

$('model').onclick = () => {
  const m = project.microphone
  const name = m?.mpn || locale.source($('modelName'))
  write('modelInfo', {
    zh: '当前使用 ' + name,
    en: 'Current model · ' + (m?.mpn || locale.english(name)),
  })
  if (m) {
    const band = m.response?.length
      ? hz(m.response[0].hz) + ' 至 ' + hz(m.response.at(-1).hz)
      : '无标定数据'
    write(
      'modelOrigin',
      locale.lines([
        locale.literal(m.source),
        '版本 ' + m.library_revision + ' · ' + m.part_id,
        '封装声孔偏移 (' + m.port_mm.join(', ') + ') mm',
        '标定范围 ' + band,
        '模型 SHA-256 ' + m.model_sha256,
      ]),
    )
  } else write('modelOrigin', '导入前请核对来源、封装朝向与测量条件。')
  $('modelDialog').showModal()
}
$('import').onclick = async () => {
  try {
    const f = await call('model')
    if (!f) return
    const m = JSON.parse((await call('profile', f.text)).text)
    if (!Number.isSafeInteger(m.library_revision)) throw new Error('库修订号超出界面可精确保存的整数范围')
    const elements = project.elements.map((e) => ({ ...e, pattern: m.pattern, axis: m.axis }))
    const p = { ...project, elements, microphone: m }
    delete p.pcb
    await update(() => ({ p, layout: shape }), 'edit', $('modelDialog'))
  } catch (e) {
    notice(e.message, '无法导入模型')
  }
}
$('ideal').onclick = () => {
  const p = clone(project)
  delete p.microphone
  delete p.pcb
  for (const e of p.elements) e.pattern = 'omni'
  update(() => ({ p, layout: shape }), 'edit', $('modelDialog'))
}

let audioJob = 0
$('audioDialog').addEventListener('close', () => ++audioJob)
function audioState(busy = false) {
  const r = recording?.report
  const located = Number.isFinite(r?.azimuth_deg) && !r.location_error
  write(
    'audioHint',
    '请选择 ' +
      project.elements.length +
      ' 通道、' +
      hz(project.sample_rate_hz) +
      ' 的同步录音，声道顺序与工程一致。',
  )
  write('audioFile', recording ? locale.literal(recording.name) : '尚未选择录音')
  write(
    'audioMeta',
    r
      ? (r.frames / r.sample_rate_hz).toFixed(2) +
          ' s · ' + (located ? r.pairs + ' 对通道 · ' + r.band_hz.map(hz).join(' – ') : '录音已读取')
      : 'PCM 或浮点 WAV',
  )
  write('doa', located ? r.azimuth_deg + '°' : r ? '无法定位' : '—')
  const focus = project.focus_mm ? '聚焦距离 ' + project.focus_mm + ' mm' : '远场'
  const details = [
    '导出目标为工程方位 ' + project.azimuth_deg + '°，俯仰 ' + project.elevation_deg + '°，' + focus + '。',
  ]
  if (r?.location_error) details.push(r.location_error + '。仍可按工程目标导出。')
  if (r?.alternatives_deg?.length) details.push('其他候选方位 ' + r.alternatives_deg.join('°、') + '°')
  if (r) details.push(...r.warnings)
  write('micInfo', busy ? '正在处理录音…' : details.join('\n'))
  $('steer').disabled = busy || !located
  $('calibrate').disabled = busy || !r
  $('spatial').disabled = busy || !r
  $('beam').disabled = busy || !r
  $('choose').disabled = busy
}
$('record').onclick = () => {
  audioState()
  $('audioDialog').showModal()
}
$('choose').onclick = async () => {
  const current = project
  const job = ++audioJob
  recording = null
  audioState(true)
  try {
    const f = await call('inspect-audio', json(current))
    if (f && job === audioJob && current === project)
      recording = { id: f.id, name: f.name, report: JSON.parse(f.text) }
  } catch (e) {
    if (job === audioJob) notice(e.message, '无法读取录音')
  } finally {
    if (job === audioJob) audioState()
  }
}
$('steer').onclick = () =>
  change(
    { azimuth_deg: recording.report.azimuth_deg, elevation_deg: 0, focus_mm: null },
    shape,
    $('audioDialog'),
  )
$('beam').onclick = async () => {
  const job = ++audioJob
  audioState(true)
  let exported
  try {
    const result = await call('beamform', json(project), String(recording.id))
    if (result) {
      const clips = JSON.parse(result.text).beam.clipped_samples
      exported = '已导出 ' + result.name + ' · ' + clips + ' 个削波样本'
    }
  } catch (e) {
    if (job === audioJob) notice(e.message, '无法导出音频')
  } finally {
    if (job === audioJob) audioState()
  }
  if (job === audioJob && exported) write('audioMeta', exported)
}
// Calibration uses a measured direction, never the automatic DOA or a beam target.
{
  const dialog = $('calDialog')
  const az = $('calAz'),
    el = $('calEl')
  const run = $('calPreview'),
    apply = $('calApply'),
    confirm = $('calConfirmed')
  let token = 0,
    preview,
    busy = false,
    applying = false
  const validAngles = () =>
    [az, el].every((field) => field.validity.valid && Number.isFinite(field.valueAsNumber))
  const sameInputs = (job) =>
    dialog.open &&
    $('audioDialog').open &&
    job?.token === token &&
    job.project === project &&
    job.recording === recording &&
    job.revision === revision &&
    job.azimuth === az.value &&
    job.elevation === el.value
  function state() {
    run.disabled = busy || !validAngles() || !recording
    run.classList.toggle('primary', !preview)
    apply.disabled = busy || !confirm.checked || !sameInputs(preview)
    $('calVerify').hidden = !sameInputs(preview)
    $('calVerify').disabled = busy
    confirm.disabled = az.disabled = el.disabled = busy
    for (const b of dialog.querySelectorAll('.close')) b.disabled = applying
    write('calPreview', busy && !applying ? '正在估计…' : '预览校准')
    write('calApply', applying ? '正在应用…' : '应用校准')
  }
  function clear(message = '', error = '') {
    ++token
    preview = null
    confirm.checked = false
    $('calReview').hidden = true
    $('calHint').hidden = !!error
    $('calRows').replaceChildren()
    $('calError').hidden = !error
    $('calStatus').hidden = !message
    write('calStatus', message)
    write('calReason', error)
    state()
  }
  function show(result) {
    const rows = $('calRows')
    const reference = project.elements.find((e) => e.weight > 0)?.id
    if (
      result.format !== 'arraycraft.calibration/1' ||
      result.frames !== recording.report.frames ||
      result.sample_rate_hz !== project.sample_rate_hz ||
      result.reference !== reference ||
      result.rows.length !== project.elements.length ||
      result.design.elements.length !== project.elements.length
    )
      throw Error('预览与当前工程或录音不符，请重新选择 WAV。')
    for (const [i, row] of result.rows.entries()) {
      const source = project.elements[i],
        updated = result.design.elements[i]
      if (
        row.id !== source.id ||
        row.id !== updated.id ||
        row.enabled !== source.weight > 0 ||
        row.gain_db !== updated.gain_db ||
        row.delay_us !== updated.delay_us ||
        !Number.isFinite(row.delay_us) ||
        !Number.isFinite(row.gain_db) ||
        (row.enabled
          ? !Number.isFinite(row.correlation) || row.correlation < 0 || row.correlation > 1
          : row.correlation != null ||
            source.gain_db !== row.gain_db ||
            source.delay_us !== row.delay_us)
      )
        throw Error('校准结果与工程声道不匹配，请重新预览。')
      const tr = rows.insertRow()
      const ref = row.id === reference
      tr.className = ref ? 'reference' : row.enabled ? '' : 'inactive'
      tr.insertCell().textContent = row.id
      locale.text(tr.insertCell(), ref ? '参考' : row.enabled ? '启用' : '停用')
      for (const value of [row.gain_db, row.delay_us, row.correlation]) {
        const cell = tr.insertCell()
        cell.textContent = value == null ? '—' : value.toFixed(3)
        if (value != null) cell.title = String(value)
      }
    }
    $('calWarnings').hidden = !result.warnings.length
    write('calWarnings', result.warnings.join('\n'))
    $('calTable').scrollTop = 0
    $('calHint').hidden = true
    $('calReview').hidden = false
  }
  $('calibrate').onclick = () => {
    if (!recording || !ready()) return
    const { frames, sample_rate_hz, channels } = recording.report
    write('calFile', locale.literal(recording.name))
    write(
      'calMeta',
      channels.length + ' 通道  ·  ' + hz(sample_rate_hz) + '  ·  ' + frames.toLocaleString() + ' 帧',
    )
    write('calReference', '参考声道  ' + (project.elements.find((e) => e.weight > 0)?.id || '—'))
    busy = false
    az.value = el.value = ''
    clear()
    dialog.showModal()
    az.focus()
  }
  dialog.onclose = () => {
    if (!dialog.open) clear()
  }
  dialog.oncancel = (event) => {
    if (applying) event.preventDefault()
  }
  confirm.onchange = state
  az.oninput = el.oninput = () => {
    const stale = !!preview || !$('calStatus').hidden
    clear(stale ? '已知方向已更改，请重新预览。' : '')
  }
  run.onclick = async () => {
    if (busy || !validAngles() || !recording) return
    busy = true
    clear()
    const job = {
      token,
      project,
      revision,
      recording,
      azimuth: az.value,
      elevation: el.value,
      request: json({
        id: recording.id,
        azimuth_deg: az.valueAsNumber,
        elevation_deg: el.valueAsNumber,
      }),
    }
    try {
      const reply = await call('calibrate', json(project), job.request)
      if (!sameInputs(job)) return
      const result = JSON.parse(reply.text)
      show(result)
      preview = { ...job, design: result.design, result }
    } catch (error) {
      if (sameInputs(job)) {
        busy = false
        clear('', error.message)
      }
    } finally {
      if (token === job.token) {
        busy = false
        state()
      }
    }
  }
  $('calVerify').onclick = () => {
    const job = preview
    if (!busy && sameInputs(job)) openVerification(job, () => sameInputs(job))
  }
  apply.onclick = async () => {
    if (!confirm.checked || busy || !sameInputs(preview)) return
    const job = preview
    busy = applying = true
    state()
    try {
      // Check the host-owned file identity again after the review interval.
      await call('check-recording', '', job.request)
      if (!sameInputs(job)) throw Error('录音或工程已更改，请重新预览。')
      await update(() => ({ p: job.design, layout: shape }), 'edit', dialog)
      if (!dialog.open) $('audioDialog').close()
    } catch (error) {
      if (dialog.open) clear('', error.message)
    } finally {
      applying = busy = false
      confirm.checked = false
      state()
    }
  }
}
status('busy')
loadFile('example').then(() => {
  if (ready()) post({ action: 'ready' })
})
