'use strict'

// The antenna view owns its input and report independently of the audio project.
{
  const dialog = $('antennaDialog'),
    choose = $('antennaChoose'),
    save = $('antennaSave')
  const polarization = $('antennaPol'),
    elevation = $('antennaElevation'),
    azimuth = $('antennaAzimuth')
  const plot = $('antennaPlot')
  let input,
    report,
    selected,
    slice,
    resultId,
    busy = '',
    epoch = 0
  const current = (job) => dialog.open && job === epoch
  const angle = (value) => value + '°'
  const gain = (value, unit = 'dBi') => (value == null ? '—' : +value.toFixed(3) + ' ' + unit)
  const frequency = (value) => {
    const [divisor, unit] = value >= 1e9 ? [1e9, 'GHz'] : value >= 1e6 ? [1e6, 'MHz'] : [1, 'Hz']
    return +(value / divisor).toPrecision(10) + ' ' + unit
  }
  const message = (id, text = '') => {
    $(id).hidden = !text
    write(id, text)
  }
  function controls() {
    for (const el of dialog.querySelectorAll('button,select')) el.disabled = !!busy
    for (const el of dialog.querySelectorAll('.close')) el.disabled = !!busy && busy !== 'antenna'
    save.disabled = !!busy || !resultId
    write('antennaSave', busy === 'antenna-save' ? '正在导出…' : '导出 JSON')
    write('antennaChoose', input ? '重新导入' : '导入 JSON')
  }
  function reset() {
    report = resultId = selected = slice = null
    $('antennaReview').hidden = true
    $('antennaHint').hidden = !!input
    write('antennaFile', input ? locale.literal(input.name) : '未选择天线文件')
    write('antennaMeta', '')
    message('antennaError')
    message('antennaStatus')
  }

  function read(file) {
    const data = JSON.parse(file.text)
    if (data?.format === 'arraycraft.antenna/1') return file
    if (data?.kind !== 'radiation' || !Array.isArray(data.fields) || !data.fields.length)
      throw Error('请选择 arraycraft.antenna/1 阵列请求或 EMCraft 单频 radiation 文件。')
    const hz = data.fields[0].hz
    if (!Number.isFinite(hz) || data.fields.some((f) => f.hz !== hz))
      throw Error('单端口导入需要单一频率。多个频率请使用阵列请求指定分析频率。')
    const request = {
      format: 'arraycraft.antenna/1',
      frequency_hz: hz,
      co_polarization: 'theta',
      elements: [{ id: 'P1', model: 'port', position_mm: [0, 0, 0], weight: [1, 0] }],
    }
    // Preserve raw model bytes, including any duplicate keys for Rust to reject.
    return {
      ...file,
      port: true,
      text: json(request).slice(0, -1) + ',"models":{"port":' + file.text + '}}',
    }
  }

  // Change only the already validated top-level string. Re-serializing an SDK
  // snapshot through Number could lose the exact u64 revision or signed zero.
  function withPolarization(text, value) {
    let depth = 0,
      key = false
    for (const token of text.matchAll(/"(?:\\.|[^"\\])*"|[{}\[\]]/g)) {
      const literal = token[0]
      if (literal === '{' || literal === '[') depth++
      else if (literal === '}' || literal === ']') depth--
      else if (depth === 1) {
        if (key)
          return text.slice(0, token.index) + json(value) + text.slice(token.index + literal.length)
        key = JSON.parse(literal) === 'co_polarization'
      }
    }
    throw Error('无法更改主极化，请重新导入请求。')
  }

  function redraw() {
    if (dialog.open && selected) plots.antenna(slice, selected)
  }
  window.addEventListener('appearancechange', redraw)
  new ResizeObserver(redraw).observe(plot)
  function selectPoint(point) {
    selected = point
    azimuth.value = String(point.azimuth_deg)
    write('antennaTotal', gain(point.realized_gain_dbi))
    write('antennaCo', gain(point.co_dbi))
    write('antennaCross', gain(point.cross_dbi))
    write('antennaXpd', gain(point.xpd_db, 'dB'))
    const warnings = []
    if (Math.abs(point.elevation_deg) === 90) warnings.push('极点无水平方位，横轴仅为极化基底标签。')
    if (!slice.some((f) => f.realized_gain_dbi !== null)) warnings.push('此截面均为零场，增益未定义。')
    warnings.push(...report.warnings)
    write('antennaWarnings', warnings.join('\n'))
    $('antennaWarnings').scrollTop = 0
    redraw()
  }
  function nearest(target) {
    let best = Infinity,
      point
    for (const p of slice) {
      const delta = Math.abs(p.azimuth_deg - target)
      const distance = Math.min(delta, 360 - delta)
      if (distance < best) {
        best = distance
        point = p
      }
    }
    selectPoint(point)
  }
  function options(el, values) {
    const fragment = document.createDocumentFragment()
    for (const v of values) fragment.append(new Option(angle(v), String(v)))
    el.replaceChildren(fragment)
  }
  function cut(el, az) {
    elevation.value = String(el)
    slice = report.fields
      .filter((p) => p.elevation_deg === el)
      .sort((a, b) => a.azimuth_deg - b.azimuth_deg)
    write('antennaAxis', Math.abs(el) === 90 ? '基底标签' : '方位')
    options(
      azimuth,
      slice.map((p) => p.azimuth_deg),
    )
    nearest(az)
  }
  $('antennaPeak').onclick = () => cut(report.peak.elevation_deg, report.peak.azimuth_deg)
  elevation.onchange = () => cut(Number(elevation.value), selected.azimuth_deg)
  azimuth.onchange = () => nearest(Number(azimuth.value))
  plot.onclick = (e) => {
    if (busy || !selected) return
    const area = plot.getBoundingClientRect()
    nearest(360 * Math.max(0, Math.min(1, (e.clientX - area.left - 51) / (area.width - 77))))
  }
  function render(reply, previous) {
    const r = JSON.parse(reply.text)
    if (
      r.format !== 'arraycraft.antenna-analysis/1' ||
      !r.fields.length ||
      (previous && r.co_polarization !== polarization.value)
    )
      throw Error('返回结果与分析请求不一致。')
    report = r
    const p = r.peak
    const meta = [
      r.elements.length + ' 阵元',
      +r.incident_power_w.toPrecision(6) + ' W 入射',
      frequency(r.frequency_hz),
      r.fields.length.toLocaleString() + ' 个方向采样',
    ]
    if (input.port) meta.unshift('单端口')
    write('antennaMeta', meta.join('　·　'))
    write('antennaGain', gain(p.realized_gain_dbi))
    write(
      'antennaDirection',
      '俯仰 ' +
        angle(p.elevation_deg) +
        '　·　' +
        (p.azimuth_defined ? '方位 ' + angle(p.azimuth_deg) : '极点无方位'),
    )
    write(
      'antennaCoupling',
      r.coupling_applied
        ? '耦合矩阵已应用　' + +r.effective_power_w.toPrecision(6) + ' W 有效'
        : '未应用耦合矩阵',
    )
    $('antennaCoupling').title = r.coupling?.source || ''
    polarization.value = r.co_polarization
    const elevations = [...new Set(r.fields.map((f) => f.elevation_deg))].sort((a, b) => b - a)
    options(elevation, elevations)
    $('antennaReview').hidden = false
    if (previous) cut(previous.elevation_deg, previous.azimuth_deg)
    else if (!p.azimuth_defined && elevations.includes(45)) cut(45, 0)
    else cut(p.elevation_deg, p.azimuth_defined ? p.azimuth_deg : 0)
    resultId = reply.id
  }
  async function analyze(load) {
    if (busy) return
    const job = ++epoch,
      previous = load ? null : selected
    busy = load ? 'antenna-file' : 'antenna'
    if (load) input = null
    reset()
    controls()
    try {
      if (load) {
        const file = await call('antenna-file')
        if (!current(job) || !file) return
        input = read(file)
        reset()
      }
      busy = 'antenna'
      controls()
      message('antennaStatus', '正在计算天线阵列…')
      const request = load ? input.text : withPolarization(input.text, polarization.value)
      const reply = await call('antenna', request, String(input.id))
      if (current(job)) render(reply, previous)
    } catch (error) {
      if (current(job)) {
        reset()
        message('antennaError', '无法计算天线阵列\n' + error.message)
      }
    } finally {
      if (current(job)) {
        busy = ''
        message('antennaStatus')
        controls()
      }
    }
  }
  choose.onclick = () => analyze(true)
  polarization.onchange = () => analyze(false)
  save.onclick = async () => {
    if (busy || !resultId) return
    const job = ++epoch
    busy = 'antenna-save'
    controls()
    message('antennaStatus')
    try {
      const file = await call('antenna-save', '', String(resultId))
      if (current(job)) message('antennaStatus', file ? '已导出 ' + file.name : '已取消导出。')
    } catch (error) {
      if (current(job)) {
        reset()
        message('antennaError', error.message)
      }
    } finally {
      if (current(job)) {
        busy = ''
        controls()
      }
    }
  }
  dialog.oncancel = (event) => {
    if (busy && busy !== 'antenna') event.preventDefault()
  }
  dialog.onclose = () => {
    if (!dialog.open) {
      ++epoch
      input = null
      reset()
    }
  }
  $('antenna').onclick = () => {
    ++epoch
    input = null
    busy = ''
    reset()
    controls()
    dialog.showModal()
  }
}
