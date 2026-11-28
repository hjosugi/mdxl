// Open an actual XLSX in a fresh browser and exercise the shipped WebAssembly editor.
// node tests/browser.mjs DIST MDXL CHROMIUM
import assert from 'node:assert/strict'
import { spawn, execFileSync } from 'node:child_process'
import { mkdir, mkdtemp, readFile, realpath, rm, stat } from 'node:fs/promises'
import { createServer } from 'node:http'
import { tmpdir } from 'node:os'
import { extname, join, resolve, sep } from 'node:path'
import { fileURLToPath } from 'node:url'
import { setTimeout as delay } from 'node:timers/promises'

const [distArg, mdxl, chrome] = process.argv.slice(2)
assert.ok(distArg && mdxl && chrome, 'usage: node tests/browser.mjs DIST MDXL CHROMIUM')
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
  inspectPage = () => js("({active:document.activeElement?.className,name:document.querySelector('.name-box')?.value,formula:document.querySelector('.formula-input')?.value,select:document.querySelector('.formula-bar select')?.outerHTML,status:document.querySelector('.status-bar')?.innerText,sheets:[...document.querySelectorAll('.sheet-tab')].map(b=>b.textContent)})")
  await command('Runtime.enable')
  await command('Page.enable')
  const viewport = (width, height, mobile) => command('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile })
  await viewport(1280, 800, false)
  await command('Page.navigate', { url: 'http://127.0.0.1:' + server.address().port })
  await until('initial workbook', () => js("!!document.querySelector('.sheet-tab.on')"))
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
  await select('B2')
  await until('validation dropdown', () => js("document.querySelector('.formula-bar select')?.options.length === 3"))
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
