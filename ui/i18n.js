'use strict'
// Bind original copy once. A locale switch updates text and accessible labels in
// place, including open dialogs, without touching form state or rerunning jobs.
const locale = (() => {
  const bindings = new WeakMap()
  const literal = (value) => ({ zh: value, en: value })
  const isEnglish = () => document.documentElement.lang === 'en'
  function english(s) {
    if (Object.hasOwn(arrayEnglish, s)) return arrayEnglish[s]
    if (!/\p{Script=Han}/u.test(s)) return s
    if (s.includes('\n')) return s.split('\n').map(english).join('\n')
    for (const [pattern, replacement] of arrayMessages) {
      if (pattern.test(s)) return s.replace(pattern, replacement)
    }
    return s
  }
  function lines(values) {
    return {
      zh: values.map((v) => v.zh ?? v).join('\n'),
      en: values.map((v) => v.en ?? english(v)).join('\n'),
    }
  }
  function tr(value) {
    if (typeof value !== 'string') return value?.[isEnglish() ? 'en' : 'zh'] ?? value ?? ''
    return isEnglish() ? english(value) : value
  }
  function apply(node, key, value) {
    const translated = tr(value)
    if (key === 'textContent') {
      if (node.textContent !== String(translated)) node.textContent = translated
    } else node.setAttribute(key, translated)
  }
  function attr(node, key, value) {
    if (!bindings.has(node)) bindings.set(node, {})
    bindings.get(node)[key] = value
    apply(node, key, value)
  }
  function text(node, value) {
    // Once a dynamic field owns its text, the original static text node must
    // stop translating even when the replacement happens to be identical.
    if (node.nodeType === Node.ELEMENT_NODE && !bindings.get(node)?.textContent)
      for (const child of node.childNodes) bindings.delete(child)
    attr(node, 'textContent', value)
  }
  const source = (node) => bindings.get(node)?.textContent ?? node.textContent
  const nodes = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT)
  while (nodes.nextNode()) {
    const node = nodes.currentNode
    const word = node.data.trim()
    if (!word || node.parentElement.closest('script,#appearanceDialog,#appearanceOpen')) continue
    if (Object.hasOwn(arrayEnglish, word)) {
      text(node, { zh: node.data, en: node.data.replace(word, arrayEnglish[word]) })
    }
  }
  for (const key of ['title', 'placeholder', 'aria-label']) {
    for (const node of document.querySelectorAll('[' + key + ']')) {
      if (!node.closest('#appearanceDialog,#appearanceOpen'))
        attr(node, key, node.getAttribute(key))
    }
  }
  let lang = document.documentElement.lang
  window.addEventListener('appearancechange', () => {
    if (lang === document.documentElement.lang) return
    lang = document.documentElement.lang
    const tree = document.createTreeWalker(
      document.body,
      NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT,
    )
    while (tree.nextNode()) {
      const node = tree.currentNode
      const fields = bindings.get(node)
      if (fields) for (const [key, value] of Object.entries(fields)) apply(node, key, value)
    }
  })
  return { tr, text, attr, literal, source, english, lines }
})()
