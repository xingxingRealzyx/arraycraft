'use strict'

// The recording owns the input. A peak only changes the export target until
// the user explicitly asks to update the workbench's steering direction.
{
  const dialog = $('spatialDialog')
  const sources = $('sourceCount'),
    loading = $('spatialLoading')
  const run = $('spatialRun'),
    beam = $('spatialBeam'),
    apply = $('spatialApply')
  const methods = { mvdr: $('spatialMvdr'), music: $('spatialMusic') }
  let method,
    session,
    spectrum,
    selected,
    busy = '',
    epoch = 0

  const current = (job) =>
    job === epoch &&
    dialog.open &&
    $('audioDialog').open &&
    project === session.project &&
    session.revision === revision &&
    recording === session.recording
  const plot = () => {
    if (spectrum && current(epoch)) plots.spectrum(spectrum, selected)
  }
  window.addEventListener('appearancechange', plot)
  new ResizeObserver(plot).observe($('spatialPlot'))
  function show(id, message) {
    $(id).hidden = !message
    write(id, message)
  }
  function status(message = '') {
    $('spatialStatus').classList.toggle('saved', !!message)
    write(
      'spatialStatus',
      message ||
        (selected
          ? '将按所选方向导出单声道 WAV。候选峰的俯仰角为 0°。'
          : '当前按工程目标导出单声道 WAV。导出不会更改工程指向。'),
    )
  }
  function issue() {
    if (!loading.validity.valid) return '对角加载须在 0.01% 至 100% 之间。'
    if (project.focus_mm != null) return '多源方位谱和 MVDR 导出需要远场工程。'
    if (session.active < 2) return 'MVDR 导出至少需要两个启用声道。'
    if (session.active < 3) return '水平测向至少需要 3 个启用且不共线的通道，可以按已知远场目标导出。'
    if (!sources.validity.valid)
      return locale.source($('sourceLabel')) + '须为 1 至 ' + sources.max + ' 的整数，且小于启用声道数。'
    return ''
  }
  function state() {
    const locked = !!busy
    for (const control of dialog.querySelectorAll('button, input')) control.disabled = locked
    for (const close of dialog.querySelectorAll('.close'))
      close.disabled = locked && busy !== 'spectrum'
    sources.disabled = locked || session.active < 3
    run.disabled = locked || !!issue()
    apply.disabled = locked || !selected
    beam.disabled = locked || !loading.validity.valid || project.focus_mm != null || session.active < 2
    write('spatialRun', busy === 'spectrum' ? '正在计算…' : '计算方位谱')
    write('spatialBeam', busy === 'mvdr-beam' ? '正在导出…' : '导出 MVDR 音频')
  }
  function targets() {
    const list = $('spatialTargets')
    list.replaceChildren()
    const entries = [null, ...(spectrum?.peaks || [])]
    for (const peak of entries) {
      const label = document.createElement('label')
      const input = document.createElement('input')
      input.type = 'radio'
      input.name = 'spatialTarget'
      input.checked = peak === selected
      const caption = peak
        ? +peak.azimuth_deg.toFixed(2) + '°　' + +peak.level_db.toFixed(2) + ' dB'
        : '工程　' + project.azimuth_deg + '° / ' + project.elevation_deg + '°'
      input.onchange = () => {
        if (!input.checked || busy) return
        selected = peak
        status()
        state()
        plot()
      }
      const text = document.createTextNode('')
      locale.text(text, caption)
      label.append(input, text)
      list.append(label)
    }
  }
  function reset(changed = false) {
    ++epoch
    selected = spectrum = null
    $('spatialReview').hidden = true
    const music = method === 'music'
    for (const [key, b] of Object.entries(methods)) {
      b.classList.toggle('on', method === key)
      b.setAttribute('aria-pressed', String(method === key))
    }
    write('sourceLabel', music ? '独立源数' : '候选上限')
    const guidance = music
      ? '请指定独立声源数。对角加载仅用于导出 MVDR 音频。'
      : '指定候选峰上限。相对谱峰不代表声源响度。'
    write('spatialHint', (changed ? '参数已更改，请重新计算。' : '') + guidance)
    show('spatialError', issue())
    targets()
    status()
    state()
  }
  $('spatial').onclick = () => {
    if (!recording || !ready()) return
    const active = project.elements.filter((e) => e.weight > 0).length
    session = { project, recording, revision, active }
    busy = ''
    method = 'mvdr'
    const r = recording.report
    write('spatialFile', locale.literal(recording.name))
    write(
      'spatialMeta',
      active +
        ' / ' +
        project.elements.length +
        ' 通道启用　·　' +
        hz(r.sample_rate_hz) +
        '　·　' +
        (r.frames / r.sample_rate_hz).toFixed(2) +
        ' s',
    )
    sources.max = String(Math.max(1, Math.min(active - 1, 8)))
    sources.value = String(Math.min(2, Number(sources.max)))
    loading.value = '1'
    reset()
    dialog.showModal()
  }
  dialog.onclose = () => {
    if (!dialog.open) {
      ++epoch
      spectrum = selected = session = null
    }
  }
  dialog.oncancel = (event) => {
    if (busy && busy !== 'spectrum') event.preventDefault()
  }
  for (const [name, b] of Object.entries(methods))
    b.onclick = () => {
      if (busy || method === name) return
      method = name
      reset(true)
    }
  sources.oninput = loading.oninput = () => reset(true)

  function check(result, format) {
    if (
      result.format !== format ||
      result.frames !== recording.report.frames ||
      result.sample_rate_hz !== project.sample_rate_hz ||
      result.active_channels !== session.active ||
      json(result.channels) !== json(project.elements.map((e) => e.id))
    ) {
      throw Error('结果与当前工程或录音不匹配，请重新选择 WAV。')
    }
  }
  async function calculate(job) {
    const request = {
      id: recording.id,
      method,
      sources: sources.valueAsNumber,
      loading: method === 'music' ? 0.01 : loading.valueAsNumber / 100,
    }
    const reply = await call('spectrum', json(project), json(request))
    if (!current(job)) return
    const r = JSON.parse(reply.text)
    check(r, 'arraycraft.spectrum/1')
    if (
      r.method !== method ||
      r.sources !== request.sources ||
      (method === 'mvdr' && r.loading !== request.loading) ||
      r.spectrum_db.length !== 360 ||
      !r.spectrum_db.every(Number.isFinite) ||
      !r.peaks.length ||
      r.peaks.length > request.sources ||
      r.peaks.some((p) => !Number.isFinite(p.azimuth_deg) || !Number.isFinite(p.level_db))
    ) {
      throw Error('频谱与当前分析条件不符，请重新计算。')
    }
    spectrum = r
    $('spatialReview').hidden = false
    write(
      'spatialBand',
      r.band_hz.map(hz).join(' – ') + '　·　' + r.bins + ' 频点　·　' + r.windows + ' 窗',
    )
    show('spatialWarnings', r.warnings.join('\n'))
    targets()
    plot()
  }
  async function exportBeam(job) {
    const target = selected
      ? { ...project, azimuth_deg: selected.azimuth_deg, elevation_deg: 0 }
      : project
    const request = { id: recording.id, loading: loading.valueAsNumber / 100 }
    const file = await call('mvdr-beam', json(target), json(request))
    if (!current(job)) return
    if (!file) return status('已取消导出。')
    const result = JSON.parse(file.text)
    check(result, 'arraycraft.mvdr-beam/1')
    if (
      result.azimuth_deg !== target.azimuth_deg ||
      result.elevation_deg !== target.elevation_deg ||
      result.loading !== request.loading
    )
      throw Error('导出回执与所选方向或加载值不一致，请复核 WAV 文件。')
    const direction = result.azimuth_deg + '° / ' + result.elevation_deg + '°'
    status(
      ['已导出 ' + file.name, direction, result.clipped_samples + ' 个削波样本'].join('　·　') +
        (result.warnings.length ? '\n' + result.warnings.join('\n') : ''),
    )
  }
  async function applyTarget(job) {
    const target = selected
    await call(
      'check-recording',
      '',
      json({ id: recording.id, azimuth_deg: target.azimuth_deg, elevation_deg: 0 }),
    )
    if (!current(job)) return
    await change({ azimuth_deg: target.azimuth_deg, elevation_deg: 0, focus_mm: null }, shape, dialog)
    if (!dialog.open) $('audioDialog').close()
  }
  async function invoke(action, task) {
    if (busy || !current(epoch)) return
    if (action === 'spectrum') reset()
    const job = ++epoch
    busy = action
    state()
    status()
    show('spatialError', '')
    try {
      await task(job)
    } catch (error) {
      if (current(job)) {
        // A stale or replaced recording can never leave a selectable peak.
        spectrum = selected = null
        $('spatialReview').hidden = true
        targets()
        show('spatialError', error.message)
        status()
      }
    } finally {
      if (epoch === job) {
        busy = ''
        state()
      }
    }
  }
  run.onclick = () => invoke('spectrum', calculate)
  beam.onclick = () => invoke('mvdr-beam', exportBeam)
  apply.onclick = () => invoke('apply', applyTarget)
}
