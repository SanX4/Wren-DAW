// Turns the pages and SVGs listed in jobs.json into PNGs with a hidden Edge window.
import { spawn } from 'node:child_process'; import { readFileSync, writeFileSync, mkdtempSync, rmSync } from 'node:fs'; import { tmpdir } from 'node:os'; import { join } from 'node:path';
const jobs = JSON.parse(readFileSync(process.argv[2])), dir = mkdtempSync(join(tmpdir(), 'wren-kit-')), wait = ms => new Promise(r => setTimeout(r, ms));
const edge = spawn(process.argv[3], ['--headless=new', '--disable-gpu', '--disable-extensions', '--no-first-run', '--hide-scrollbars', '--allow-file-access-from-files', '--remote-debugging-port=9388', '--user-data-dir=' + dir, 'about:blank'], { stdio: 'ignore' });
try {
  let tab; for (let i = 0; i < 40 && !tab; i++) { await wait(250); try { tab = (await (await fetch('http://127.0.0.1:9388/json')).json()).find(t => t.type === 'page' && t.url === 'about:blank'); } catch {} }
  const ws = new WebSocket(tab.webSocketDebuggerUrl); await new Promise(r => ws.onopen = r);
  let n = 0, loaded; const back = {};
  ws.onmessage = m => { const d = JSON.parse(m.data); if (d.id) back[d.id](d.result ?? d.error); else if (d.method === 'Page.loadEventFired') loaded?.(); };
  const cmd = (method, params = {}) => new Promise(r => { back[++n] = r; ws.send(JSON.stringify({ id: n, method, params })); });
  await cmd('Page.enable');
  for (const j of jobs) {
    await cmd('Emulation.setDeviceMetricsOverride', { width: j.w, height: j.h, deviceScaleFactor: 1, mobile: false });
    await cmd('Emulation.setDefaultBackgroundColorOverride', { color: { r: 0, g: 0, b: 0, a: 0 } });
    const done = new Promise(r => loaded = r); await cmd('Page.navigate', { url: j.src }); await done;
    await cmd('Runtime.evaluate', { expression: 'document.fonts ? document.fonts.ready.then(() => 1) : 1', awaitPromise: true });
    writeFileSync(j.out, Buffer.from((await cmd('Page.captureScreenshot', { format: 'png' })).data, 'base64'));
  }
  ws.close();
} finally { edge.kill(); await wait(500); try { rmSync(dir, { recursive: true, force: true }); } catch {} }
