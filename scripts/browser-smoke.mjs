import {chromium} from 'playwright-core';
import {createServer} from 'node:http';
import assert from 'node:assert/strict';

const app = await chromium.connectOverCDP(process.env.HAOPAPER_CDP ?? 'http://127.0.0.1:9227');
const browser = await chromium.connectOverCDP(process.env.HAOPAPER_BROWSER_CDP ?? 'http://127.0.0.1:9231');
const appPage = app.contexts()[0].pages()[0];
const context = browser.contexts()[0];
const rpc = command => appPage.evaluate(command => window.__TAURI__.core.invoke('dispatch', {
  envelope: {version: 1, request_id: crypto.randomUUID(), command}
}), command);
let clicks = 0;
const server = createServer((request, response) => {
  if (request.url === '/click') {clicks++; response.end(String(clicks)); return;}
  response.writeHead(200, {'Content-Type': 'text/html; charset=utf-8', 'Set-Cookie': 'haopaper-fixture=ready; SameSite=Lax'});
  response.end(`<!doctype html><meta charset="utf-8"><title>HAOPaper browser fixture</title><h1>仅供功能验收</h1>
    <p>${request.headers.cookie?.includes('haopaper-fixture=ready') ? '已沿用测试会话' : '测试会话已建立'}</p>
    <label>研究内容<input placeholder="研究内容" oninput="document.querySelector('output').textContent=this.value"></label>
    <output></output><button onclick="fetch('/click').then(r=>r.text()).then(t=>document.querySelector('#count').textContent='点击次数 '+t)">记录一次</button><p id="count">点击次数 0</p>`);
});
await new Promise(resolve => server.listen(9842, '0.0.0.0', resolve));
const personal = await context.newPage();
let project;
let tabsClosed = false;
const delay = () => new Promise(resolve => setTimeout(resolve, 300));
async function submit(action) {
  return rpc({type: 'browser_action', payload: {project_id: project.id, scope_id: null, action}});
}
async function receipt(id, states = ['completed', 'blocked', 'unknown'], timeout = 35000) {
  const started = Date.now();
  while (Date.now() - started < timeout) {
    const result = await rpc({type: 'browser_action_detail', payload: {project_id: project.id, action_id: id}});
    if (result && states.includes(result.state)) return result;
    await delay();
  }
  throw new Error(`Browser action ${id} did not reach ${states.join('/')}`);
}
async function execute(action) {
  const accepted = await submit(action);
  const result = await receipt(accepted.object_id);
  assert.equal(result.state, 'completed', JSON.stringify(result.receipt));
  return result;
}
try {
  await personal.goto('http://127.0.0.1:9842/user-tab');
  const status = await rpc({type: 'browser_status'});
  assert.equal(status.default_browser, 'edge');
  assert.equal(status.automation_ready, true, status.reason);
  project = await rpc({type: 'create_project', payload: {title: '浏览器原生闭环验收', brief: '验证浏览器动作、会话与回执恢复；仅使用本机测试网页。'}});
  const nav = await execute({type: 'navigate', url: 'http://127.0.0.1:9842/research'});
  const tabId = nav.receipt.result.tab_id;
  let snap = await execute({type: 'snapshot', tab_id: tabId});
  assert(snap.receipt.result.text.includes('已沿用测试会话'));
  const input = snap.receipt.result.nodes.find(n => n.tag === 'input');
  const button = snap.receipt.result.nodes.find(n => n.tag === 'button');
  const document = snap.receipt.result.document_id;
  await execute({type: 'fill', tab_id: tabId, document_id: document, ref: input.ref, value: '证据🔬'});
  await execute({type: 'click', tab_id: tabId, document_id: document, ref: button.ref});
  snap = await execute({type: 'snapshot', tab_id: tabId});
  assert(snap.receipt.result.text.includes('证据🔬'));
  assert.equal(clicks, 1);

  // Drop the receipt after the real page effect and durable extension write, then
  // reconnect and recover that exact receipt. The application must not click again.
  const worker = context.serviceWorkers().find(w => w.url().endsWith('/background.js'));
  assert(worker, 'HAOPaper extension worker missing');
  await worker.evaluate(() => {
    const current = port;
    const original = current.postMessage.bind(current);
    current.postMessage = message => {
      if (message.kind === 'receipt' && message.result?.clicked) {
        current.disconnect();
        if (port === current) {port = null; connection = {...connection, state: 'disconnected'};}
      } else original(message);
    };
  });
  const dropped = await submit({type: 'click', tab_id: tabId, document_id: document, ref: button.ref});
  const uncertain = await receipt(dropped.object_id, ['unknown']);
  assert.equal(uncertain.state, 'unknown');
  assert.equal(clicks, 2);
  const popup = context.pages().find(p => p.url().endsWith('/popup.html'));
  await popup.getByRole('button', {name: '连接桌面应用'}).click();
  for (let i=0;i<60;i++) {if ((await rpc({type:'browser_status'})).automation_ready) break;await delay();}
  const reconciliation = await submit({type:'reconcile',request_id:dropped.object_id});
  const recovered = await receipt(reconciliation.object_id, ['completed'], 90000);
  assert.equal(recovered.receipt.result.receipt.id, dropped.object_id);
  assert.equal((await receipt(dropped.object_id, ['completed'])).state, 'completed');
  assert.equal(clicks, 2);
  await execute({type: 'close_task'});
  tabsClosed = true;
  assert.equal(personal.isClosed(), false);
  console.log(JSON.stringify({default_browser: status.default_browser,profile_session_reused: true,
    navigation: true,snapshot: true,fill: true,click: true,disconnected_receipt_recovered: true,
    click_count: clicks,unrelated_tab_retained: true,project_id: project.id}));
} finally {
  if (project && !tabsClosed) {
    try {await execute({type:'close_task'});} catch {}
  }
  if (!personal.isClosed()) await personal.close();
  server.close();
  server.closeAllConnections();
  await browser.close();
  await app.close();
}
