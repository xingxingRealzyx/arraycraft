// Coordinates in CSS pixels. Analysis always comes from the bundled Rust binary.
const plots = (() => {
  const PI = Math.PI,
    rad = PI / 180,
    cos = Math.cos,
    sin = Math.sin,
    $ = (id) => document.getElementById(id)
  // Dark scene colors describe geometry and field magnitude. Plot furniture
  // shares the surrounding panel palette, including after a system change.
  let accent, text, grid, panel, ink, warning
  function readPalette() {
    const css = getComputedStyle(document.documentElement)
    const token = name => css.getPropertyValue('--' + name).trim()
    accent = token('blue')
    text = token('muted')
    grid = token('line')
    panel = token('panel')
    ink = token('ink')
    warning = token('warn')
  }
  readPalette()
  window.addEventListener('appearancechange', readPalette, true)
  const ice = '#b1c1db',
    mint = '#6aebcf',
    amber = '#ffc979'
  const clamp = (x, a, b) => Math.max(a, Math.min(b, x))
  const point = (r, a) => [r * cos(a), -r * sin(a)]
  const angle = (p) => (Math.atan2(-p[1], p[0]) / rad + 360) % 360
  const mouse = (event, el) => {
    const b = el.getBoundingClientRect()
    return [event.clientX - b.left, event.clientY - b.top]
  }
  let zoom = 1,
    spin = -0.55,
    tilt = 0.48,
    selection = -1,
    vertical = false,
    scene,
    polarGeom,
    scanGeom,
    drag = null
  let project, report, shape, callbacks
  function draw(id, fn) {
    const el = $(id),
      w = el.clientWidth,
      h = el.clientHeight
    if (!w || !h) return
    const scale = window.devicePixelRatio || 1
    el.width = w * scale
    el.height = h * scale
    const ctx = el.getContext('2d')
    ctx.scale(scale, scale)
    ctx.lineCap = 'round'
    ctx.lineJoin = 'round'
    function path(points, c, width = 1, fill = null, dash = []) {
      if (!points.length) return
      ctx.beginPath()
      for (const [x, y] of points) ctx.lineTo(x, y)
      if (fill) {
        ctx.fillStyle = fill
        ctx.fill()
      }
      if (c) {
        ctx.strokeStyle = c
        ctx.lineWidth = width
        ctx.setLineDash(dash)
        ctx.stroke()
      }
    }
    function dot(x, y, r, fill, c, width = 1) {
      ctx.beginPath()
      ctx.arc(x, y, r, 0, PI * 2)
      if (fill) {
        ctx.fillStyle = fill
        ctx.fill()
      }
      if (c) {
        ctx.strokeStyle = c
        ctx.lineWidth = width
        ctx.setLineDash([])
        ctx.stroke()
      }
    }
    function label(x, y, s, color = text, size = 12, align = 'center') {
      ctx.fillStyle = color
      ctx.font = size + 'px Menlo, monospace'
      ctx.textBaseline = 'middle'
      ctx.textAlign = align
      ctx.fillText(s, x, y)
    }
    fn({ ctx, path, dot, label, w, h })
  }
  function plan() {
    draw('plan', ({ ctx, path, dot, label, w, h }) => {
      let positions = project.elements.map((e) => e.position_mm)
      const center = positions.reduce(
        (m, p) => [m[0] + p[0] / positions.length, m[1] + p[1] / positions.length],
        [0, 0],
      )
      const x = w * 0.5,
        y = h * 0.5 + Math.min(14, h * 0.03)
      const span = (i) => Math.max(...positions.map((p) => Math.abs(p[i] - center[i])))
      const extent = Math.max(span(0), span(1)) || 25
      const scale = (zoom * Math.max(8, Math.min((w - 155) / 2, (h - 110) / 2, h * 0.315))) / extent
      const pixels = positions.map((p) => [
        x + (p[0] - center[0]) * scale,
        y - (p[1] - center[1]) * scale,
      ])
      scene = { pixels, x, y, scale, center }
      const rule = Math.pow(10, Math.floor(Math.log10(82 / scale)))
      const len = rule * (rule * 5 * scale <= 85 ? 5 : rule * 2 * scale <= 85 ? 2 : 1),
        step = len * scale * 0.4
      ctx.fillStyle = '#101d32'
      ctx.fillRect(0, 0, w, h)
      for (let i = -Math.ceil(w / 2 / step); i <= Math.ceil(w / 2 / step); i++)
        path(
          [
            [x + i * step, 0],
            [x + i * step, h],
          ],
          i % 5 ? '#162842' : '#203555',
          0.8,
        )
      for (let i = -Math.ceil(h / step); i <= Math.ceil(h / step); i++)
        path(
          [
            [0, y + i * step],
            [w, y + i * step],
          ],
          i % 5 ? '#162842' : '#203555',
          0.8,
        )
      path(
        [
          [0, y],
          [w, y],
        ],
        '#415779',
        1,
        null,
        [5, 5],
      )
      path(
        [
          [x, 0],
          [x, h],
        ],
        '#415779',
        1,
        null,
        [5, 5],
      )
      const aim = project.azimuth_deg * rad
      const r = scale * span(0)
      if (shape === 'ring' && pixels.length > 1) {
        dot(x, y, r, null, '#527bc0', 1.5)
        dot(x, y, r / 2, null, '#294362')
        for (const p of pixels) path([[x, y], p], '#445f87', 1, null, [4, 5])
        if (r > 95 && pixels.length < 11) {
          const a = PI * 0.83
          const pos = (d) => [x + d * cos(a), y - d * sin(a)]
          path([pos(12), pos(r * 0.99)], '#a4bcc5')
          const [bx, by] = pos(r * 0.56)
          ctx.fillStyle = '#101d32'
          ctx.fillRect(bx - 34, by - 11, 68, 22)
          label(bx, by, +(r / scale).toPrecision(4) + ' mm', ice, 12)
        }
      } else if (shape === 'line') path(pixels, '#527bc0', 1.6)
      // An arrow indicates the look direction. Parallel waves denote a distant source.
      ctx.save()
      ctx.translate(x, y)
      ctx.rotate(-aim)
      const bound = Math.min(
        (w / 2 - 25) / Math.max(0.01, Math.abs(cos(aim))),
        (h / 2 - 34) / Math.max(0.01, Math.abs(sin(aim))),
      )
      const arrow = bound * 0.67
      for (let i = 0; i < 3; i++) {
        const u = arrow + (0.1 + i * 0.09) * bound,
          hh = Math.min(h * 0.255, bound * 0.5)
        ctx.beginPath()
        ctx.moveTo(u, hh)
        ctx.quadraticCurveTo(u - (project.focus_mm ? hh * 0.93 : hh * 0.39), 0, u, -hh)
        ctx.lineWidth = 1.7
        ctx.strokeStyle = ['#bc975f', '#776e54', '#465f68'][i]
        ctx.setLineDash([])
        ctx.stroke()
      }
      path(
        [
          [0, 0],
          [arrow, 0],
        ],
        amber,
        2,
      )
      path(
        [
          [arrow + 2, 0],
          [arrow - 11, 6],
          [arrow - 11, -6],
        ],
        null,
        1,
        amber,
      )
      ctx.restore()
      label(
        x + (arrow - 12) * cos(aim),
        y - (arrow - 12) * sin(aim) - (w < 600 ? 44 : 24),
        +project.azimuth_deg.toFixed(1) + '°',
        amber,
        13,
      )
      path(
        [
          [x - 7, y],
          [x + 7, y],
        ],
        '#d8f9f2',
        1.4,
      )
      path(
        [
          [x, y - 7],
          [x, y + 7],
        ],
        '#d8f9f2',
        1.4,
      )
      const size = clamp(Math.min(h / 29, (report?.min_spacing_mm ?? 50) * scale * 0.3), 5, 17)
      pixels.forEach(([u, v], i) => {
        if (drag?.i === i) [u, v] = drag.here
        const picked = i === selection || drag?.i === i
        if (picked) dot(u, v, size + 5, null, amber, 1.8)
        dot(u, v, size, '#1b3d66', '#4b73ac', 1)
        dot(u, v, size * 0.59, project.elements[i].weight ? mint : ice)
        dot(u, v, size * 0.29, '#122944')
        dot(u, v, size * 0.12, '#b4faec')
        let dx = 0,
          dy = 0
        if (shape === 'line') {
          dx = 31
        } else if (shape === 'ring') {
          const a = angle([u - x, v - y]) * rad
          dx = 32 * cos(a)
          dy = -34 * sin(a)
          if (Math.abs(dy) < 5) dy = -22
        } else dy = -size - 13
        if (size > 10 || picked)
          label(u + dx, v + dy, project.elements[i].id.slice(0, 10), picked ? amber : '#ddfff7', 13)
      })
      path(
        [
          [25, h - 47],
          [25, h - 40],
          [25, h - 44],
          [25 + len * scale, h - 44],
          [25 + len * scale, h - 47],
          [25 + len * scale, h - 40],
        ],
        ice,
        1.3,
      )
      label(25 + (len * scale) / 2, h - 24, Number(len.toPrecision(4)) + ' mm', ice)
    })
  }
  function sphere() {
    if (!report) return
    draw('surface', ({ path, label, w, h, ctx }) => {
      const radius = Math.min(h * 0.43, w * 0.4) * zoom
      const project3 = (x, y, z) => {
        const u = cos(spin) * x - sin(spin) * y,
          v = sin(spin) * x + cos(spin) * y
        return [
          w / 2 + radius * u,
          h * 0.54 - radius * (v * sin(tilt) + z * cos(tilt)),
          -v * cos(tilt) + z * sin(tilt),
        ]
      }
      const labels = []
      for (const [j, axis] of [
        [0, 'X'],
        [1, 'Y'],
        [2, 'Z'],
      ]) {
        const a = [0, 0, 0]
        a[j] = 1.11
        const p = project3(...a)
        path([project3(...a.map((x) => -x)), p], '#4a6977', 1, null, [5, 4])
        labels.push({ axis, x: p[0], y: p[1] })
      }
      const mesh = report.sphere_db.map((row, i) =>
        row.map((db, j) => {
          const a = j * 5 * rad,
            e = (i * 5 - 90) * rad,
            r = clamp(1 + db / 40, 0, 1)
          return [...project3(r * cos(a) * cos(e), r * sin(a) * cos(e), r * sin(e)), r]
        }),
      )
      const faces = []
      for (let i = 1; i < mesh.length; i++)
        for (let j = 0; j < mesh[i].length; j++) {
          const k = (j + 1) % mesh[i].length
          const p = [mesh[i - 1][j], mesh[i][j], mesh[i][k], mesh[i - 1][k]]
          const avg = (q) => p.reduce((a, b) => a + b[q] / 4, 0)
          faces.push({ p, depth: avg(2), r: avg(3), el: (i - 18) / 18 })
        }
      for (const { p, r, depth, el } of faces.sort((a, b) => a.depth - b.depth)) {
        const light = 32 + r * 19 + el * 14 + depth * 8
        path([...p, p[0]], 'rgba(7,66,76,.47)', 0.7, 'hsl(' + (211 - r * 49) + ' 72% ' + light + '%)')
      }
      for (const { axis, x, y } of labels) {
        ctx.fillStyle = '#101d32cf'
        ctx.beginPath()
        ctx.arc(x, y, 10, 0, PI * 2)
        ctx.fill()
        label(x, y, axis, '#d1f7fb')
      }
      const grad = ctx.createLinearGradient(23, 0, 148, 0)
      grad.addColorStop(0, '#174974')
      grad.addColorStop(1, mint)
      ctx.fillStyle = grad
      ctx.fillRect(23, h - 46, 125, 6)
      label(23, h - 23, '−40 dB', ice, 11, 'left')
      label(148, h - 23, '0 dB', ice, 11, 'right')
    })
  }
  function polar() {
    if (!report) return
    draw('polar', ({ path, dot, label, w, h }) => {
      const x = w / 2,
        y = h / 2 + 4,
        r = Math.min(w / 2 - 33, h / 2 - 34)
      const pos = (db, a) => {
        const [u, v] = point(clamp(1 + db / 40, 0, 1) * r, a * rad)
        return [x + u, y + v]
      }
      for (let i = 1; i <= 4; i++) dot(x, y, (r * i) / 4, null, grid)
      for (let a = 0; a < 360; a += 30) {
        const [u, v] = point(r + 18, a * rad)
        path([[x, y], pos(0, a)], grid)
        // Elevation is an actual single -90 to +90 degree meridian.
        if (!vertical || a <= 90 || a >= 270)
          label(x + u, y + v, (vertical && a >= 270 ? a - 360 : a) + '°', text, 11)
      }
      const data = vertical ? report.elevation_db : report.azimuth_db
      const pts = data.map((db, i) => pos(db, vertical ? i - 90 : i))
      if (!vertical) pts.push(pts[0])
      path(pts, accent, 2, accent + '32')
      const a = vertical ? project.elevation_deg : project.azimuth_deg
      const target = pos(report.target_db, a)
      path([[x, y], pos(0, a)], accent, 1, null, [4, 4])
      dot(...target, 4.4, accent, panel, 1.6)
      for (let i = 1; i <= 3; i++) label(x + 6, y - (i * r) / 4, '−' + (40 - i * 10), text, 10, 'left')
      if (vertical) label(x - r * 0.55, y - 10, locale.tr('俯仰'), text, 11)
      polarGeom = { x, y, data }
    })
  }
  function sweep() {
    if (!report) return
    draw('sweep', ({ path, label, w, h, ctx, dot }) => {
      const data = report.sweep,
        l = 54,
        r = w - 28,
        t = 22,
        b = h - 34
      const max = Math.max(180, ...data.map((d) => Math.ceil((d.beamwidth_deg || 0) / 60) * 60))
      const pos = (i, d) => [l + ((r - l) * i) / (data.length - 1), b - ((b - t) * d.beamwidth_deg) / max]
      for (let v = 0; v <= max; v += 60) {
        let y = b - ((b - t) * v) / max
        path(
          [
            [l, y],
            [r, y],
          ],
          grid,
        )
        label(l - 12, y, v + '°', text, 11, 'right')
      }
      for (let i = 0; i < data.length; i += 12) {
        const hz = +data[i].frequency_hz.toPrecision(5)
        label(pos(i, data[i])[0], b + 19, hz >= 1000 ? hz / 1000 + 'k' : hz + ' Hz', text, 11)
      }
      let pts = [],
        valid = 0
      const stroke = () => {
        if (pts.length === 1) dot(...pts[0], 3)
        else path(pts, accent, 2.4)
        pts = []
      }
      data.forEach((d, i) => {
        if (d.beamwidth_deg == null) {
          stroke()
          return
        }
        valid++
        const p = pos(i, d)
        pts.push(p)
        if (d.frequency_hz === project.frequency_hz) {
          path(
            [
              [p[0], t],
              [p[0], b],
            ],
            text,
            1,
            null,
            [3, 4],
          )
          dot(...p, 5, accent, panel, 2)
        }
      })
      stroke()
      if (!valid) label(w / 2, h / 2, locale.tr('当前范围没有半功率交点'))
      scanGeom = { l, r, data }
    })
  }
  function redraw() {
    if (!project) return
    if ($('plan').hidden) sphere()
    else plan()
    polar()
    sweep()
  }
  function render(p, r, layout) {
    project = p
    report = r
    shape = layout
    redraw()
  }
  function highlight(i) {
    selection = i
    if (project) plan()
  }
  function fit() {
    zoom = 1
    spin = -0.55
    tilt = 0.48
    redraw()
  }
  function init(handlers) {
    callbacks = handlers
    const p = $('plan'),
      s = $('surface'),
      polarEl = $('polar')
    const setZoom = (f) => {
      zoom = clamp(zoom * f, 0.25, 5)
      redraw()
    }
    $('zoomIn').onclick = () => setZoom(1.2)
    $('zoomOut').onclick = () => setZoom(1 / 1.2)
    $('fit').onclick = fit
    for (const el of [p, s]) {
      el.onwheel = (e) => {
        e.preventDefault()
        setZoom(Math.exp(-0.003 * e.deltaY))
      }
      el.onpointerdown = (e) => {
        if (e.button || !scene) return
        const here = mouse(e, el),
          dist = scene.pixels.map((q) => Math.hypot(q[0] - here[0], q[1] - here[1]))
        const i = Math.min(...dist) <= 21 ? dist.indexOf(Math.min(...dist)) : -1
        drag = { start: here, here, i: el === p ? i : -1, spin, tilt, geom: scene }
        el.setPointerCapture(e.pointerId)
      }
      el.onpointermove = (e) => {
        if (!drag) return
        drag.here = mouse(e, el)
        if (el === s) {
          spin = drag.spin + (drag.here[0] - drag.start[0]) / 100
          tilt = clamp(drag.tilt + (drag.here[1] - drag.start[1]) / 100, -1.57, 1.57)
          sphere()
        } else if (drag.i >= 0) plan()
      }
      el.onpointercancel = () => {
        drag = null
        redraw()
      }
      el.onpointerup = (e) => {
        if (!drag) return
        const { start, i, geom } = drag
        drag = null
        if (el !== p) return
        const [u, v] = mouse(e, p),
          { scale, center, x, y } = geom
        if (i < 0) {
          if (Math.hypot(u - x, v - y) > 10) callbacks.steer(Math.round(angle([u - x, v - y])) % 360)
        } else if (Math.hypot(u - start[0], v - start[1]) < 4) callbacks.edit(i)
        else
          callbacks.move(
            i,
            +((u - x) / scale + center[0]).toFixed(3),
            +((y - v) / scale + center[1]).toFixed(3),
          )
        redraw()
      }
    }
    for (const el of [$('sphereTab'), $('planTab')])
      el.onclick = () => {
        const beam = el.id === 'sphereTab'
        p.hidden = beam
        s.hidden = !beam
        write('hint', beam ? '拖动旋转视图' : '拖动阵元以调整')
        $('sphereTab').classList.toggle('on', beam)
        $('planTab').classList.toggle('on', !beam)
        fit()
      }
    for (const el of [$('horizontal'), $('vertical')])
      el.onclick = () => {
        vertical = el.id === 'vertical'
        $('vertical').classList.toggle('on', vertical)
        $('horizontal').classList.toggle('on', !vertical)
        polar()
      }
    polarEl.onpointermove = (e) => {
      if (!polarGeom) return
      const [u, v] = mouse(e, polarEl),
        { x, y, data } = polarGeom
      let deg = Math.round(angle([u - x, v - y])) % 360
      if (vertical && deg > 180) deg -= 360
      const db = data[vertical ? deg + 90 : deg]
      write('probe', db == null ? '俯仰范围 −90° … 90°' : deg + '°　' + db.toFixed(2) + ' dB')
    }
    polarEl.onpointerleave = () => write('probe', '归一化响应　0 … −40 dB')
    const scan = $('sweep')
    function choose(e) {
      if (!scanGeom) return
      const { l, r, data } = scanGeom
      const d =
        data[
          clamp(Math.round(((mouse(e, scan)[0] - l) / (r - l)) * (data.length - 1)), 0, data.length - 1)
        ]
      write(
        'sweepLabel',
        +d.frequency_hz.toFixed(2) +
          ' Hz　' +
          (d.beamwidth_deg == null ? '无交点' : d.beamwidth_deg.toFixed(1) + '°'),
      )
      return d
    }
    scan.onpointermove = choose
    scan.onclick = (e) => {
      const d = choose(e)
      if (d) callbacks.freq(d.frequency_hz)
    }
    scan.onpointerleave = () => write('sweepLabel', '半功率波束宽度（°）')
    const resize = new ResizeObserver(redraw)
    ;[p, s, scan, polarEl].forEach((el) => resize.observe(el))
  }
  function spectrum(report, selected) {
    draw('spatialPlot', ({ path, dot, label, w, h }) => {
      const { spectrum_db: db, peaks } = report
      const range = Math.max(4, 4 * Math.ceil(-Math.min(...db) / 4))
      const x = (degrees) => 47 + (degrees * (w - 74)) / 360
      const y = (level) => 16 - (level * (h - 45)) / range
      for (let j = 0; j <= 4; j++) {
        const a = j * 90,
          level = (-j * range) / 4
        path(
          [
            [x(a), y(0)],
            [x(a), y(-range)],
          ],
          grid,
        )
        path(
          [
            [x(0), y(level)],
            [x(360), y(level)],
          ],
          grid,
        )
        label(39, y(level), String(level), text, 12, 'right')
        label(x(a), h - 12, a + '°')
      }
      // Repeat zero at the right edge, preserving the circular 359° → 0° sample.
      path(
        [...db, db[0]].map((v, i) => [x(i), y(v)]),
        accent,
        2,
      )
      const labels = []
      for (const peak of [...peaks].sort((a, b) => Number(b === selected) - Number(a === selected))) {
        const angle = peak.azimuth_deg
        const px = x(angle),
          py = y(peak.level_db)
        const color = peak === selected ? warning : accent
        dot(px, py, peak === selected ? 5 : 4, color, panel)
        const left = px > w - 68
        const lx = px + (left ? -29 : 29),
          ly = py + (py > h - 54 ? -12 : 12)
        if (labels.every(([a, b]) => Math.abs(a - lx) > 45 || Math.abs(b - ly) > 16)) {
          label(lx, ly, +angle.toFixed(1) + '°', color)
          labels.push([lx, ly])
        }
      }
    })
  }
  function antenna(slice, selected) {
    draw('antennaPlot', ({ path, dot, label, w, h }) => {
      const series = [
        ['realized_gain_dbi', ink, 3.5],
        ['co_dbi', accent, 2.4],
        ['cross_dbi', warning, 1.9],
      ]
      let low = Infinity, high = -Infinity
      for (const p of slice) {
        for (const [key] of series) {
          if (p[key] == null) continue
          low = Math.min(low, p[key])
          high = Math.max(high, p[key])
        }
      }
      if (!Number.isFinite(low)) {
        label(w / 2, h / 2, locale.tr('此截面均为零场，增益未定义。'))
        return
      }
      const max = Math.ceil(high)
      const step = Math.max(1, Math.ceil((max - low) / 4))
      const x = (angle) => 51 + angle * (w - 77) / 360
      const y = (dB) => 15 + ((max - dB) / (4 * step)) * (h - 45)
      for (let i = 0; i <= 4; i++) {
        const px = x(i * 90), level = max - i * step
        path([[px, 15], [px, h - 30]], grid)
        path([[51, y(level)], [w - 26, y(level)]], grid)
        label(42, y(level), String(level), text, 12, 'right')
        label(px, h - 12, i * 90 + '°')
      }
      const marker = x(selected.azimuth_deg)
      path([[marker, 15], [marker, h - 30]], accent)
      // Only sampled directions are known. Never join gaps or convert null to 0 dBi.
      for (const [key, color, radius] of series) {
        for (const point of slice) {
          if (point[key] != null) dot(x(point.azimuth_deg), y(point[key]), radius, color)
        }
      }
    })
  }
  return { render, init, redraw, highlight, fit, spectrum, antenna }
})()
