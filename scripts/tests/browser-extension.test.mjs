import {test} from 'node:test';
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import vm from 'node:vm';
import {webcrypto} from 'node:crypto';

const source = await readFile(new URL('../../browser-extension/shared/background.js', import.meta.url), 'utf8');
const id = () => webcrypto.randomUUID();
function event() {
  const listeners = new Set();
  return {addListener: f => listeners.add(f), removeListener: f => listeners.delete(f),
    emit: (...args) => { for (const f of listeners) f(...args); }};
}
function storage() {
  const values = {};
  return {async get(keys) { return structuredClone(keys === null ? values : Object.fromEntries(
    (Array.isArray(keys) ? keys : [keys]).filter(k => k in values).map(k => [k, values[k]]))); },
  async set(value) {Object.assign(values, structuredClone(value));},
  async remove(keys) {for (const k of Array.isArray(keys) ? keys : [keys]) delete values[k];}};
}
function fixture(local = storage()) {
  const tabs = new Map([[1, {id: 1, url: 'https://example.org/user', status: 'complete'}]]);
  const calls = {created: 0, removed: [], scripts: 0};
  const port = {onDisconnect: event(), onMessage: event(), postMessage() {}};
  const api = {storage: {local, session: storage()}, permissions: {
    async contains() {return true;}, async getAll() {return {origins: ['https://*/*']};}},
    runtime: {id: 'a'.repeat(32), getManifest: () => ({version: '0.1.0'}), connectNative: () => port,
      onMessage: event(), onStartup: event(), onInstalled: event()},
    tabs: {onUpdated: event(), async create({url}) {const tab = {id: ++calls.created + 1, url, status: 'complete'};tabs.set(tab.id, tab);return tab;},
      async get(id) {if (!tabs.has(id)) throw new Error('No tab');return tabs.get(id);},
      async remove(id) {calls.removed.push(id);tabs.delete(id);}},
    scripting: {async executeScript() {calls.scripts++;throw new Error('Page closed');}}};
  const context = vm.createContext({chrome: api, crypto: webcrypto, URL, TextEncoder, setTimeout, clearTimeout,
    navigator: {userAgent: 'Chrome'}, document: {body: {innerText: 'A🧪B'}, title: 'Unicode', querySelectorAll: () => []},
    location: {href: 'https://example.org/fixture'}});
  vm.runInContext(source, context);
  return {api, context, calls, port, tabs, async action(action, taskId, actionId = id(), session) {
    context.input = {id: actionId, task_id: taskId, action, session_id: session ?? await vm.runInContext('sessionId()', context)};
    return vm.runInContext('execute(input)', context);
  }};
}

test('duplicate navigation never repeats; task cleanup retains unrelated tabs and receipt tombstones', async () => {
  const f = fixture(), task = id(), action = id();
  await vm.runInContext('connect()', f.context);
  const first = await f.action({type: 'navigate', url: 'https://example.org/research'}, task, action);
  assert.equal(first.state, 'completed');
  assert.equal((await f.action({type: 'navigate', url: 'https://example.org/research'}, task, action)).result.tab_id, first.result.tab_id);
  assert.equal(f.calls.created, 1);
  const close = await f.action({type: 'close_task'}, task);
  f.port.onMessage.emit({version: 1, kind: 'ack', id: close.id});
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(f.calls.removed, [first.result.tab_id]);
  assert(f.tabs.has(1));
  await f.action({type: 'navigate', url: 'https://example.org/research'}, task, action);
  assert.equal(f.calls.created, 1);
});

test('browser restart cannot claim recycled tab ids; read failure is known while click failure stays unknown', async () => {
  const f = fixture(), task = id();
  const first = await f.action({type: 'navigate', url: 'https://example.org/research'}, task);
  assert.equal((await f.action({type: 'snapshot', tab_id: first.result.tab_id}, task)).state, 'blocked');
  assert.equal((await f.action({type: 'click', tab_id: first.result.tab_id, document_id: id(), ref: '1'}, task)).state, 'unknown');
  const restarted = fixture(f.api.storage.local);
  restarted.tabs.set(first.result.tab_id, {id: first.result.tab_id, url: 'https://example.org/user-recycled', status: 'complete'});
  assert.equal((await restarted.action({type: 'snapshot', tab_id: first.result.tab_id}, task)).state, 'blocked');
  await restarted.action({type: 'close_task'}, task);
  assert(restarted.tabs.has(first.result.tab_id));
  assert.equal(restarted.calls.scripts, 0);
});

test('snapshot pagination does not split a non-BMP character', () => {
  const f = fixture();
  const first = vm.runInContext('pageAction({type:"snapshot",text_length:2})', f.context);
  assert.equal(first.text, 'A🧪');
  assert.equal(first.next_text_offset, 3);
  const next = vm.runInContext('pageAction({type:"snapshot",text_offset:3,text_length:2})', f.context);
  assert.equal(next.text, 'B');
  assert.equal(next.next_text_offset, null);
});
