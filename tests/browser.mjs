// Open an actual XLSX in a fresh browser and exercise the shipped WebAssembly editor.
// node tests/browser.mjs DIST MDXL CHROMIUM [--screenshots DIR]
import assert from 'node:assert/strict'
import { spawn, execFileSync } from 'node:child_process'
import { mkdir, mkdtemp, readFile, realpath, rm, stat, writeFile } from 'node:fs/promises'
import { createServer } from 'node:http'
import { tmpdir } from 'node:os'
import { extname, join, resolve, sep } from 'node:path'
import { fileURLToPath } from 'node:url'
import { setTimeout as delay } from 'node:timers/promises'

const [distArg, mdxl, chrome, option, screenshots] = process.argv.slice(2)
assert.ok(distArg && mdxl && chrome && (!option || (option === '--screenshots' && screenshots)),
  'usage: node tests/browser.mjs DIST MDXL CHROMIUM [--screenshots DIR]')
const dist = await realpath(distArg)
const tmp = await mkdtemp(join(tmpdir(), 'mdxl-browser-'))
const workbook = join(tmp, 'order.xlsx')
const types = { '.html': 'text/html', '.js': 'text/javascript', '.wasm': 'application/wasm', '.svg': 'image/svg+xml' }
const server = createServer(async (req, res) => {
  try {
    const pathname = new URL(req.url, 'http://localhost').pathname
    const path = resolve(dist, '.' + (pathname === '/' ? '/index.html' : pathname))
    if (!path.startsWith(dist + sep)) throw Error('invalid path')
    const bytes = await readFile(path)
    res.writeHead(200, { 'Content-Type': types[extname(path)] || 'application/octet-stream' })
    res.end(bytes)
  } catch {
    res.writeHead(404).end()
  }
})
let browser, socket
let inspectPage
const errors = []
async function until(label, check) {
  const end = Date.now() + 45000
  while (Date.now() < end) {
    if (errors.length) throw Error(errors.join('\n'))
    if (browser && browser.exitCode !== null) throw Error('Chromium exited: ' + browser.exitCode)
    const result = await check()
    if (result) return result
    await delay(100)
  }
  throw Error('Timed out: ' + label + (inspectPage ? '\n' + JSON.stringify(await inspectPage()) : ''))
}
try {
  const fixture = fileURLToPath(new URL('../examples/order.md', import.meta.url))
  execFileSync(mdxl, ['convert', fixture, workbook], { stdio: 'inherit' })
  const pdf = join(tmp, 'order.pdf')
  execFileSync(mdxl, ['convert', fixture, pdf], { stdio: 'inherit' })
  await new Promise((ok, fail) => server.once('error', fail).listen(0, '127.0.0.1', ok))
  const profile = join(tmp, 'profile')
  const extra = process.env.MDXL_CHROME_NO_SANDBOX === '1' ? ['--no-sandbox'] : []
  browser = spawn(chrome, ['--headless', '--disable-gpu', '--disable-dev-shm-usage', '--no-first-run',
    '--remote-debugging-port=0', '--user-data-dir=' + profile, ...extra, 'about:blank'], { stdio: 'ignore' })
  browser.on('error', err => errors.push(err.message))
  const port = await until('DevTools port', async () => {
    try { return (await readFile(join(profile, 'DevToolsActivePort'), 'utf8')).split('\n')[0] } catch { return false }
  })
  const pages = await (await fetch('http://127.0.0.1:' + port + '/json/list')).json()
  socket = new WebSocket(pages.find(p => p.type === 'page').webSocketDebuggerUrl)
  await new Promise((ok, fail) => { socket.onopen = ok; socket.onerror = fail })
  let serial = 0
  const pending = new Map()
  socket.onmessage = event => {
    const m = JSON.parse(event.data)
    if (m.method === 'Runtime.exceptionThrown') errors.push(m.params.exceptionDetails.exception?.description || m.params.exceptionDetails.text)
    if (!pending.has(m.id)) return
    const { ok, fail } = pending.get(m.id)
    pending.delete(m.id)
    if (m.error) fail(Error(m.error.message)); else ok(m.result)
  }
  function command(method, params = {}) {
    return new Promise((ok, fail) => { const id = ++serial; pending.set(id, { ok, fail }); socket.send(JSON.stringify({ id, method, params })) })
  }
  async function js(expression) {
    const { exceptionDetails, result } = await command('Runtime.evaluate', { expression, returnByValue: true })
    if (exceptionDetails) throw Error(result.description)
    return result.value
  }
  async function capture(name) {
    if (!screenshots) return
    await mkdir(screenshots, { recursive: true })
    const { data } = await command('Page.captureScreenshot', { format: 'png' })
    await writeFile(join(screenshots, name + '.png'), Buffer.from(data, 'base64'))
  }
  inspectPage = () => js("({active:document.activeElement?.className,name:document.querySelector('.name-box')?.value,formula:document.querySelector('.formula-input')?.value,select:document.querySelector('.formula-bar select')?.outerHTML,status:document.querySelector('.status-bar')?.innerText,sheets:[...document.querySelectorAll('.sheet-tab')].map(b=>b.textContent)})")
  await command('Runtime.enable')
  await command('Page.enable')
  const viewport = (width, height, mobile) => command('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile })
  await viewport(1280, 800, false)
  await command('Page.navigate', { url: 'http://127.0.0.1:' + server.address().port })
  await until('initial workbook', () => js("!!document.querySelector('.sheet-tab.on')"))
  await until('sample chart', () => js("!!document.querySelector('.objects svg')"))
  const zoomPalette = await js("(()=>{const s=getComputedStyle(document.querySelector('.zoom'));return [s.color,s.backgroundColor]})()")
  function luminance(rgb) {
    const channels = rgb.match(/[\d.]+/g).map(Number)
    assert.ok(channels.length === 3 || channels[3] === 1, 'zoom color must be opaque')
    const linear = channels.slice(0, 3).map(n => n / 255).map(n => n <= 0.04045 ? n / 12.92 : ((n + 0.055) / 1.055) ** 2.4)
    return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2]
  }
  const [dark, light] = zoomPalette.map(luminance).sort((a, b) => a - b)
  assert.ok((light + 0.05) / (dark + 0.05) >= 4.5, 'zoom text contrast')
  await capture('desktop')
  const { root } = await command('DOM.getDocument')
  const { nodeId } = await command('DOM.querySelector', { nodeId: root.nodeId, selector: '#mdxl-file' })
  await command('DOM.setFileInputFiles', { nodeId, files: [workbook] })
  const cellText = expr => js("Array.from(document.querySelectorAll('.cell')).some(c => c.textContent === " + JSON.stringify(expr) + ")")
  await until('XLSX sheets and calculated value', async () =>
    await js("document.querySelector('.sheet-tab.on')?.textContent.trim() === '発注'") && await cellText('4200'))
  assert.deepEqual(await js("Array.from(document.querySelectorAll('.sheet-tab'), e => e.textContent.trim())"), ['発注', '集計'])
  assert.equal(await js("document.querySelector('ruby rt')?.textContent"), 'とうきょう')
  assert.ok(await js("!!document.querySelector('.cell[title*=本社分]')"))
  async function select(address) {
    await js("document.querySelector('.name-box').focus()")
    await until('name box focus', () => js("document.activeElement.matches('.name-box')"))
    await js("document.querySelector('.name-box').select()")
    await command('Input.insertText', { text: address })
    await until('name box address', () => js("document.querySelector('.name-box').value === " + JSON.stringify(address)))
    await command('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13 })
    await command('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13 })
  }
  async function key(key, code, vk, modifiers = 0) {
    for (const type of ['keyDown', 'keyUp']) {
      await command('Input.dispatchKeyEvent', { type, key, code, windowsVirtualKeyCode: vk, modifiers })
    }
  }
  async function clickPoint(x, y, button = 'left') {
    for (const type of ['mousePressed', 'mouseReleased']) {
      await command('Input.dispatchMouseEvent', { type, x, y, button, clickCount: 1 })
    }
  }
  await select('C2')
  await key('1', 'Digit1', 49, 2)
  await until('modal focus', () => js("document.activeElement?.closest('[role=dialog]') !== null"))
  await key('Delete', 'Delete', 46)
  await key('Escape', 'Escape', 27)
  await until('dialog closed without clearing quantity', () => js("!document.querySelector('.modal') && document.querySelector('.formula-input').value === '3'"))
  await select('A1:B2')
  for (const expected of ['A2', 'B1', 'B2', 'A1']) {
    await key('Enter', 'Enter', 13)
    await until('active cell ' + expected, () => js("document.querySelector('#mdxl-input').getAttribute('aria-label').includes(' " + expected + " ') && document.querySelector('.name-box').value === 'A1:B2'"))
  }
  const bottom = await js("(()=>{const b=document.querySelector('.grid-view').getBoundingClientRect(); return [b.right-22,b.bottom-16]})()")
  await clickPoint(...bottom, 'right')
  await until('context menu fits viewport', () => js("(()=>{const b=document.querySelector('.menu.context')?.getBoundingClientRect(); return b && b.left>=0 && b.top>=0 && b.right<=innerWidth && b.bottom<=innerHeight})()"))
  await key('Escape', 'Escape', 27)
  await until('context menu dismissed', () => js("!document.querySelector('.menu.context')"))
  await select('B2')
  await until('validation dropdown', () => js("document.querySelector('.formula-bar select')?.options.length === 3"))
  await until('list shows saved cell value', () => js("document.querySelector('.formula-bar select')?.value === '確認中'"))
  await js("const sel=document.querySelector('.formula-bar select'); sel.value='確定'; sel.dispatchEvent(new Event('change',{bubbles:true}))")
  await until('list edit', () => cellText('確定'))
  await select('C2')
  await js("document.querySelector('.formula-input').focus()")
  await js("{const f=document.querySelector('.formula-input'); f.value='4'; f.dispatchEvent(new Event('input',{bubbles:true}));}")
  await command('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13 })
  await command('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13 })
  await until('recalculated total', () => cellText('5600'))
  await js("Array.from(document.querySelectorAll('.sheet-tab')).at(-1).click()")
  await until('cross-sheet formula', async () => await cellText('発注金額') && await cellText('5600'))
  const downloads = join(tmp, 'downloads')
  await mkdir(downloads)
  await command('Browser.setDownloadBehavior', { behavior: 'allow', downloadPath: downloads })
  await js("Array.from(document.querySelectorAll('.toolbar button')).find(b => b.textContent.includes('ファイル')).click()")
  await until('Excel export menu', () => js("!!Array.from(document.querySelectorAll('.menu button')).find(b => b.textContent.includes('Excel'))"))
  await js("Array.from(document.querySelectorAll('.menu button')).find(b => b.textContent.includes('Excel')).click()")
  const downloaded = join(downloads, 'order.xlsx')
  await until('exported workbook', async () => { try { return (await stat(downloaded)).size > 0 } catch { return false } })
  assert.match(execFileSync(mdxl, ['get', downloaded, '集計!B2'], { encoding: 'utf8' }), /5600/)
  await command('DOM.setFileInputFiles', { nodeId, files: [pdf] })
  await until('restored source from PDF', async () => await cellText('4200') && await cellText('確認中'))
  await viewport(390, 844, true)
  await until('mobile viewport', () => js("document.querySelector('.grid-view').getBoundingClientRect().width > 0 && !!document.querySelector('.sheet-tab.on')"))
  await select('A2')
  await js("document.querySelector('.note-toggle').click()")
  await until('mobile formula and note layout', () => js("document.querySelector('.note-editor') && document.querySelector('.formula-input').getBoundingClientRect().width >= 60"))
  async function clickCell(column, row) {
    const point = await js(`(()=>{
      const bounds = selector => document.querySelector(selector)?.getBoundingClientRect();
      const c = bounds('[role=columnheader][aria-colindex="${column}"]');
      const r = bounds('[role=rowheader][aria-rowindex="${row}"]');
      return c && r && [c.x+c.width/2, r.y+r.height/2];
    })()`)
    assert.ok(point, 'cell headers are visible')
    await clickPoint(...point)
  }
  await clickCell(2, 2)
  await until('mobile hit matches visible B2', () => js("document.querySelector('.name-box').value === 'B2' && document.activeElement?.id === 'mdxl-input'"))
  await viewport(320, 568, true)
  await until('320px formula bar with note and list', () => js("innerWidth === 320 && !!document.querySelector('.note-editor') && document.querySelector('.cell-options')?.value === '確認中' && document.querySelector('.formula-input').getBoundingClientRect().width >= 100"))
  await capture('note-320')
  await select('Z100')
  await until('distant headers scrolled into view', () => js("document.querySelector('.scroller').scrollTop > 0 && document.querySelector('.scroller').scrollLeft > 0 && !!document.querySelector('[role=rowheader][aria-rowindex=\"99\"]')"))
  await clickCell(25, 99)
  await until('hit after scrolling matches Y99', () => js("document.querySelector('.name-box').value === 'Y99'"))
  assert.deepEqual(errors, [])
  console.log('Chromium passed: XLSX import and export, rich text and note, dropdown, cross-sheet recalculation, PDF import, narrow viewport')
} finally {
  socket?.close()
  if (browser?.pid && browser.exitCode === null) {
    const stopped = new Promise(ok => browser.once('exit', ok))
    browser.kill('SIGTERM')
    await stopped
  }
  server.closeAllConnections()
  server.close()
  await rm(tmp, { recursive: true, force: true, maxRetries: 3 })
}
