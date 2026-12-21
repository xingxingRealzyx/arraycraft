'use strict'

// A verification is an independent check of one calibration preview. It
// cannot commit changes or replace the recording selected for calibration.
let verificationEpoch = 0
function openVerification(preview, samePreview) {
  const dialog = $('verifyDialog')
  const source = $('verifySource'),
    limit = $('verifyLimit'),
    confirmed = $('verifyConfirmed')
  const choose = $('verifyChoose'),
    run = $('verifyRun'),
    save = $('verifySave')
  const rows = $('verifyRows')
  const { recording, project, result } = preview
  const channels = project.elements.map((e) => e.id)
  const check = $('verifyCheck')
  const pickers = Array.from($('verifyInputs').querySelectorAll('button'))
  const selected = new Map()
  let evidence = null, checkFailed = false
  const verdict = { pass: '限值内', fail: '超限', ambiguous: '有歧义', unrated: '未设限值' }
  let inputs = [],
    names = [],
    report,
    batch,
    busy = ''
  const current = (epoch) => dialog.open && epoch === verificationEpoch && samePreview()
  const valid = (field) => field.validity.valid && Number.isFinite(field.valueAsNumber)
  const angle = (n) => +n.toFixed(3) + '°'
  const message = (id, text = '') => {
    $(id).hidden = !text
    write(id, text)
  }
  function state() {
    for (const el of dialog.querySelectorAll('button,input,select')) el.disabled = !!busy
    for (const close of dialog.querySelectorAll('.close')) close.disabled = !!busy && busy !== 'verify'
    check.disabled = !!busy || !project.pcb
    $('verifyInputs').hidden = !check.checked
    for (const picker of pickers) {
      const file = selected.get(picker.dataset.role)
      picker.disabled = !!busy || !check.checked
      picker.classList.toggle('empty', !file)
      locale.text(picker.querySelector('span'), file ? locale.literal(file.name) : '选择 JSON')
      locale.attr(picker, 'title', locale.literal(file?.name ?? ''))
    }
    showEvidence()
    confirmed.disabled = !!busy || !batch
    run.disabled =
      !!busy || !batch || !confirmed.checked || !limit.validity.valid || !inputs.every(valid) ||
      (check.checked && selected.size !== pickers.length)
    save.disabled = !!busy || !report
    write('verifyRun', busy === 'verify' ? '正在复验…' : '开始复验')
    write('verifyChoose', names.length ? '重选 WAV' : '选择复验 WAV')
    write('verifySave', busy === 'verification-save' ? '正在导出…' : '导出 JSON')
  }
  function showEvidence() {
    let text, style = ''
    if (!project.pcb) text = '未绑定 PCB，仅比较录音。'
    else if (!check.checked) {
      text = '未核对当前 PCB，仅比较录音。'
      style = 'ambiguous'
    } else if (evidence) {
      const revision = evidence.current_revision, rate = hz(result.sample_rate_hz)
      text = {
        zh: `已核对 · 板图 r${revision} · ${channels.length} 声道 · ${rate}`,
        en: `Checked · Board r${revision} · ${channels.length} channels · ${rate}`,
      }
      style = 'pass'
    } else if (checkFailed) {
      text = '核对未完成。请检查所选文件。'
      style = 'ambiguous'
    } else if (!selected.size) text = '请选择三份 JSON。开始复验时核对。'
    else text = {
      zh: `已选择 ${selected.size} / 3 份文件。开始复验时核对。`,
      en: `${selected.size} of 3 files selected. Checked when verification starts.`,
    }
    $('verifyEvidence').className = style
    write('verifyEvidence', text)
  }
  function clear() {
    ++verificationEpoch
    report = null
    evidence = null
    checkFailed = false
    for (const row of rows.rows) {
      for (const cell of Array.from(row.cells).slice(2)) {
        locale.text(cell, '—')
        cell.className = ''
        locale.attr(cell, 'title', '')
      }
    }
    $('verifySummary').hidden = true
    $('verifyScope').hidden = true
    message('verifyError')
    message('verifyWarnings')
    message('verifyStatus')
  }
  function changed() {
    const stale = !!report
    clear()
    const invalid = !limit.validity.valid
    const missing = inputs.some((el) => !valid(el))
    if (invalid) message('verifyError', '绝对误差限值须在 0° 至 180° 之间，留空时只比较误差。')
    const guidance = missing
      ? '请按实测位置填写 −360° 至 360° 的水平方位。'
      : !batch
        ? '限值范围 0° 至 180°。留空时只比较误差。'
        : !confirmed.checked
          ? '开始前请核对全部 WAV 声道顺序。'
          : ''
    message('verifyStatus', (stale ? '输入已更改，请重新复验。' : '') + guidance)
    state()
  }
  function replaceFiles(files, id) {
    names = files
    batch = id
    confirmed.checked = false
    rows.replaceChildren()
    inputs = names.map((name) => {
      const row = rows.insertRow()
      row.insertCell().textContent = name
      const label = document.createElement('label')
      const input = document.createElement('input')
      input.type = 'number'
      input.required = true
      input.min = '-360'
      input.max = '360'
      input.step = 'any'
      locale.attr(input, 'placeholder', '必填')
      locale.attr(input, 'aria-label', name + ' 已知方位角')
      input.oninput = changed
      label.append(input, '°')
      row.insertCell().append(label)
      for (let i = 0; i < 3; i++) row.insertCell()
      return input
    })
    $('verifyTable').scrollTop = 0
    $('verifyEmpty').hidden = !!batch
    changed()
  }
  function render(data, request) {
    const r = JSON.parse(data.text)
    if (
      r.format !== 'arraycraft.verification/1' ||
      r.source !== request.source ||
      r.limit_deg !== request.limit_deg ||
      json(r.channels) !== json(channels) ||
      json(r.calibration) !== json(result) ||
      r.calibration_name !== recording.name ||
      r.rows.length !== names.length ||
      r.rows.some((v, i) => v.name !== names[i] || v.expected_deg !== request.bearings_deg[i]) ||
      r.pcb_matches !== (project.pcb ? true : null) ||
      r.hardware_validation !== 'unverified' ||
      r.pcb_check?.status !== (check.checked ? 'matched' : project.pcb ? 'unchecked' : 'unmapped') ||
      (check.checked && (!Number.isSafeInteger(r.pcb_check.current_revision) ||
        !['placement', 'model', 'capture'].every((key) =>
          /^[a-f0-9]{64}$/.test(r.pcb_check[key + '_file_sha256']))))
    )
      throw Error('录音、校准值或声道顺序与当前预览不符，请重新核对。')
    const warnings = new Set()
    let ambiguous = false
    for (const [i, trial] of r.rows.entries()) {
      const cells = rows.rows[i].cells
      for (const [index, value] of [trial.before, trial.after].entries()) {
        const cell = cells[index + 2]
        const stage = index === 0 ? '校准前' : '校准后'
        const offset = value.error_deg
        locale.text(cell, angle(value.azimuth_deg) + '   ' + (offset > 0 ? '+' : '') + angle(offset))
        locale.attr(cell, 'title', stage + '方位 ' + value.azimuth_deg + '°，环形误差 ' + offset + '°')
        if (value.alternatives_deg.length) {
          warnings.add(
            trial.name + ' · ' + stage + '其他候选 ' + value.alternatives_deg.map(angle).join('、'),
          )
        }
        for (const warning of value.warnings) warnings.add(warning)
      }
      ambiguous ||= trial.status === 'ambiguous'
      locale.text(cells[4], verdict[trial.status])
      cells[4].className = trial.status
      if (trial.status === 'fail') cells[3].className = 'fail'
    }
    if (ambiguous && r.status !== 'ambiguous') throw Error('复验判定与逐项结果不一致。')
    const compare = (key) => angle(r.before[key]) + ' → ' + angle(r.after[key])
    write('verifyMean', compare('mae_deg'))
    write('verifyWorst', compare('max_abs_deg'))
    write('verifyVerdict', verdict[r.status])
    $('verifyVerdict').className = r.status
    $('verifySummary').hidden = false
    $('verifyScope').hidden = false
    if (check.checked) evidence = r.pcb_check
    const notes = [...r.warnings, ...r.calibration.warnings, ...warnings]
    message('verifyWarnings', [...new Set(notes)].join('\n'))
    $('verifyWarnings').scrollTop = $('verifyTable').scrollTop = 0
    report = data.id
  }
  async function perform(action, role) {
    if (busy || !samePreview()) return
    busy = action
    if (action === 'verification-json') {
      selected.delete(role)
      confirmed.checked = false
      clear()
    }
    if (action === 'verification-files') replaceFiles([], null)
    if (action === 'verify') clear()
    const epoch = ++verificationEpoch
    state()
    message('verifyError')
    message('verifyStatus')
    const checks = check.checked && (action === 'verify' || action === 'verification-save')
      ? pickers.map((p) => selected.get(p.dataset.role).id)
      : undefined
    const kind = json({ id: recording.id, batch, report, checks, role })
    try {
      if (action === 'verification-json') {
        const file = await call(action, '', kind)
        if (!current(epoch)) return
        if (file) selected.set(role, file)
        else message('verifyStatus', '已取消选择。')
      } else if (action === 'verification-files') {
        const files = await call(action, '', kind)
        if (!current(epoch)) return
        if (files) replaceFiles(JSON.parse(files.text), files.id)
        else message('verifyStatus', '已取消选择。')
      } else if (action === 'verify') {
        const request = {
          design: project,
          azimuth_deg: result.azimuth_deg,
          elevation_deg: result.elevation_deg,
          source: source.value,
          channels,
          bearings_deg: inputs.map((input) => input.valueAsNumber),
          limit_deg: limit.value === '' ? null : limit.valueAsNumber,
        }
        const reply = await call(action, json(request), kind)
        if (current(epoch)) render(reply, request)
      } else {
        const file = await call(action, '', kind)
        if (current(epoch)) message('verifyStatus', file ? '已导出 ' + file.name : '已取消导出。')
      }
    } catch (error) {
      if (!current(epoch)) return
      clear()
      checkFailed = check.checked && action !== 'verification-files'
      message('verifyError', error.message)
    } finally {
      if (dialog.open && samePreview() && dialog.onclose === close) {
        busy = ''
        state()
        if (!$('verifyError').hidden) $('verifyError').scrollIntoView({ block: 'nearest' })
        else if (report && action === 'verify') $('verifyScope').scrollIntoView({ block: 'nearest' })
        else if (action === 'verification-save') $('verifyStatus').scrollIntoView({ block: 'nearest' })
      }
    }
  }
  function close() {
    if (!dialog.open) ++verificationEpoch
  }
  write('verifyFile', '校准录音　' + recording.name)
  write(
    'verifyMeta',
    '方位 ' +
      result.azimuth_deg +
      '°　·　俯仰 ' +
      result.elevation_deg +
      '°　·　' +
      hz(result.sample_rate_hz),
  )
  $('verifyChannels').replaceChildren(
    ...channels.map((name) => {
      const item = document.createElement('li')
      item.textContent = name
      return item
    }),
  )
  source.value = 'unspecified'
  limit.value = ''
  $('verifyCheckLabel').hidden = !project.pcb
  check.checked = !!project.pcb
  check.onchange = () => {
    selected.clear()
    confirmed.checked = false
    changed()
  }
  for (const p of pickers) p.onclick = () => perform('verification-json', p.dataset.role)
  replaceFiles([], null)
  source.onchange = limit.oninput = confirmed.onchange = changed
  choose.onclick = () => perform('verification-files')
  run.onclick = () => perform('verify')
  save.onclick = () => perform('verification-save')
  dialog.onclose = close
  dialog.oncancel = (e) => {
    if (busy && busy !== 'verify') e.preventDefault()
  }
  dialog.showModal()
  dialog.querySelector('section').scrollTop = 0
}
