'use strict'

// Keep the source file and the editable WAV ordering local to this dialog.
// Only the result of a second, explicitly ordered solve enters the undo stack.
{
  const dialog = $('pcbDialog')
  const confirmOrder = $('pcbConfirmed')
  const choose = $('pcbChoose')
  const apply = $('pcbApply')
  let job = 0,
    preview,
    applying = false
  const identity = () => {
    const m = project.microphone
    return m.mpn + '   ·   ' + m.part_id + '   ·   公共库 #' + m.library_revision
  }
  function reset(file = '', error = '') {
    preview = null
    dialog.classList.remove('review')
    $('pcbRows').replaceChildren()
    $('pcbReview').hidden = true
    $('pcbHint').hidden = !!error
    $('pcbError').hidden = !error
    write('pcbReason', error)
    $('pcbFile').title = ''
    $('pcbMeta').title = ''
    write('pcbFile', file ? locale.literal(file) : '尚未选择文件')
    write('pcbMeta', error ? '未通过导入检查' : identity())
    write('pcbChoose', error ? '重新选择' : '选择 JSON')
    write(
      'pcbInstructions',
      error
        ? '请重新选择文件，或回到阵元模型导入匹配的型号。'
        : '只导入与当前模型和公共库版本匹配的声孔。\n请准备录音设备的通道表，逐个核对位号。',
    )
    $('pcbInstructions').hidden = false
    choose.disabled = false
    confirmOrder.checked = false
    apply.disabled = true
  }
  function renderRows(focusIndex, direction) {
    confirmOrder.checked = false
    apply.disabled = true
    const { rows } = preview
    const body = $('pcbRows')
    body.replaceChildren()
    for (const [index, row] of rows.entries()) {
      const tr = body.insertRow()
      tr.insertCell().textContent = index + 1
      tr.insertCell().textContent = row.reference
      locale.text(tr.insertCell(), row.side === 'top' ? '顶面' : '底面')
      for (const vector of [row.position_mm, row.axis]) {
        const cell = tr.insertCell()
        cell.title = vector.join(', ')
        cell.textContent = vector.map((v) => +v.toFixed(6)).join(', ')
      }
      const controls = tr.insertCell()
      for (const move of [-1, 1]) {
        const b = document.createElement('button')
        const next = index + move
        b.disabled = next < 0 || next >= rows.length
        const label = (move < 0 ? '上移 ' : '下移 ') + row.reference
        locale.attr(b, 'title', label)
        locale.attr(b, 'aria-label', label)
        b.textContent = move < 0 ? '↑' : '↓'
        b.onclick = () => {
          if (applying) return
          rows.splice(index, 1)
          rows.splice(next, 0, row)
          renderRows(next, move)
        }
        controls.append(b)
      }
    }
    if (focusIndex != null) {
      const buttons = body.rows[focusIndex].querySelectorAll('button')
      const same = buttons[direction < 0 ? 0 : 1]
      const active = same.disabled ? buttons[direction < 0 ? 1 : 0] : same
      active.focus({ preventScroll: true })
      active.scrollIntoView({ block: 'nearest' })
    }
  }
  function review(file, result) {
    const { board } = result
    const m = project.microphone
    preview = { file, rows: result.rows }
    dialog.classList.add('review')
    $('pcbReview').hidden = false
    $('pcbHint').hidden = true
    $('pcbInstructions').hidden = true
    write('pcbFile', locale.literal(file.name))
    $('pcbFile').title = 'PCB SHA-256 ' + board.board_sha256
    const omitted = board.dnp.join(', ')
    const dnp = omitted
      ? '   ·   未装 ' + (omitted.length > 64 ? board.dnp.length + ' 件' : omitted)
      : ''
    $('pcbMeta').title = omitted
    write(
      'pcbMeta',
      'PCB #' +
        board.revision +
        '   ·   ' +
        result.rows.length +
        ' 个声孔   ·   板厚 ' +
        board.thickness_nm / 1e6 +
        ' mm' +
        dnp,
    )
    write('pcbChoose', '重新选择')
    write('pcbIdentity', identity())
    const digest = (s) => s.slice(0, 8) + '…' + s.slice(-8)
    write(
      'pcbDigest',
      '库 SHA-256  ' + digest(m.library_sha256) + '      模型 SHA-256  ' + digest(m.model_sha256),
    )
    locale.attr($('pcbDigest'), 'title', '库 SHA-256 ' + m.library_sha256 + '\n模型 SHA-256 ' + m.model_sha256)
    renderRows()
    $('pcbTable').scrollTop = 0
  }
  async function solve(file, channels) {
    // Pass the source verbatim. JSON.parse/stringify here would hide duplicate keys
    // and round 64-bit revisions or coordinates before the CLI could validate them.
    const input =
      '{"design":' + json(project) + ',"board":' + file.text + ',"channels":' + json(channels) + '}'
    const result = JSON.parse((await call('pcb', input)).text)
    checkBoardIntegers(result.board)
    return result
  }
  $('pcbImport').onclick = () => {
    if (!ready() || !project.microphone) return
    ++job
    reset()
    dialog.showModal()
    choose.focus()
  }
  dialog.onclose = () => {
    if (!dialog.open) {
      ++job
      preview = null
    }
  }
  dialog.oncancel = (e) => {
    if (applying) e.preventDefault()
  }
  choose.onclick = async () => {
    const token = ++job
    const current = () => token === job && dialog.open
    reset()
    choose.disabled = true
    write('pcbMeta', '正在选择文件…')
    let file
    try {
      file = await call('pcb-file')
      if (!current()) return
      if (!file) return reset()
      write('pcbFile', locale.literal(file.name))
      write('pcbMeta', '正在检查声孔和库身份…')
      const result = await solve(file, null)
      if (current()) review(file, result)
    } catch (e) {
      if (current()) reset(file?.name, e.message)
    } finally {
      if (current()) choose.disabled = false
    }
  }
  confirmOrder.onchange = () => {
    apply.disabled = !preview || !confirmOrder.checked || applying
  }
  apply.onclick = async () => {
    if (!preview || !confirmOrder.checked || applying || !ready()) return
    const { file, rows } = preview
    applying = true
    const controls = [...dialog.querySelectorAll('button:enabled, input:enabled')]
    for (const el of controls) el.disabled = true
    write('pcbApply', '正在应用…')
    try {
      const { design } = await solve(
        file,
        rows.map((row) => row.reference),
      )
      await update(() => ({ p: design, layout: { kind: 'custom' } }), 'edit', dialog)
    } catch (e) {
      reset(file.name, e.message)
    } finally {
      applying = false
      for (const el of controls) el.disabled = false
      write('pcbApply', '应用阵列')
      apply.disabled = true
      confirmOrder.checked = false
    }
  }
}
