/* HAOPaper's browser-side transport. Research decisions and credentials stay in Rust. */
const api = globalThis.browser ?? globalThis.chrome;
const protocolVersion = 1;
let port = null;
let connecting = null;
let connection = {state: 'disconnected', message: '打开 HAOPaper 后连接'};
let serial = Promise.resolve();
let browserSession = null;

async function sessionId() {
  if (browserSession) return browserSession;
  const saved = await api.storage.session.get('sessionId');
  browserSession = saved.sessionId ?? crypto.randomUUID();
  await api.storage.session.set({sessionId: browserSession});
  return browserSession;
}

async function identity() {
  const saved = await api.storage.local.get(['profileId']);
  if (!saved.profileId) saved.profileId = crypto.randomUUID();
  await api.storage.local.set(saved);
  const family = api.runtime.getBrowserInfo ? 'firefox' : /Edg\//.test(navigator.userAgent) ? 'edge' : 'chrome';
  const permissions = await api.permissions.getAll();
  return {version: protocolVersion, kind: 'hello', browser: family, extension_id: api.runtime.id,
    profile_id: saved.profileId, session_id: await sessionId(), extension_version: api.runtime.getManifest().version,
    capabilities: ['navigate', 'snapshot', 'click', 'fill', 'close_task', 'reconcile'], origins: permissions.origins ?? []};
}

async function connect() {
  if (port) return connection;
  if (connecting) return connecting;
  connecting = (async () => {
    const hello = await identity();
    const current = api.runtime.connectNative('com.haopaper.browser');
    port = current;
    connection = {state: 'connecting', message: '正在连接桌面应用', ...hello};
    current.onDisconnect.addListener(() => {
      if (port !== current) return;
      connection = {...connection, state: 'disconnected', message: api.runtime.lastError?.message ?? '桌面应用连接已关闭'};
      port = null;
    });
    current.onMessage.addListener(message => {
      if (message.version !== protocolVersion) return;
      if (message.kind === 'hello_ack') {
        connection = {...connection, state: message.ready ? 'connected' : 'unavailable', message: message.message,
          workspace_id: message.workspace_id};
        return;
      }
      if (message.kind === 'ack') {
        // The desktop has durably saved the result. Keep a small tombstone so a
        // duplicate command can never repeat a click or form edit.
        api.storage.local.get(`receipt:${message.id}`).then(saved => {
          const receipt = saved[`receipt:${message.id}`];
          if (receipt?.state === 'completed') return api.storage.local.set({[`receipt:${message.id}`]:
            {id: receipt.id, task_id: receipt.task_id, session_id: receipt.session_id, state: 'completed', persisted: true, finished_at: receipt.finished_at}});
        }).catch(() => {});
        return;
      }
      if (message.kind === 'action') {
        serial = serial.then(() => execute(message)).then(result => {
          if (port === current) current.postMessage({version: protocolVersion, kind: 'receipt', ...result});
        }).catch(error => {
          if (port === current) current.postMessage({version: protocolVersion, kind: 'receipt', id: message.id,
            task_id: message.task_id, state: 'unknown', error: error.message});
        });
      }
    });
    current.postMessage(hello);
    return connection;
  })();
  try { return await connecting; } finally { connecting = null; }
}

function validId(id) { return typeof id === 'string' && /^[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$/i.test(id); }
function webUrl(value) {
  const url = new URL(value);
  if (!['http:', 'https:'].includes(url.protocol) || url.username || url.password) throw new Error('仅支持不含认证信息的 HTTP/HTTPS 页面');
  return url;
}
async function tabKey(taskId) { return `tabs:${await sessionId()}:${taskId}`; }
async function ownedTabs(taskId) { const key = await tabKey(taskId); return (await api.storage.local.get(key))[key] ?? []; }
async function saveReceipt(receipt) { await api.storage.local.set({[`receipt:${receipt.id}`]: receipt}); return receipt; }

async function waitForPage(tabId) {
  if ((await api.tabs.get(tabId)).status === 'complete') return;
  await new Promise(resolve => {
    const finish = () => { clearTimeout(timer); api.tabs.onUpdated.removeListener(updated); resolve(); };
    const updated = (id, change) => { if (id === tabId && change.status === 'complete') finish(); };
    const timer = setTimeout(finish, 15000);
    api.tabs.onUpdated.addListener(updated);
    api.tabs.get(tabId).then(tab => { if (tab.status === 'complete') finish(); }, finish);
  });
}

async function execute(message) {
  if (!validId(message.id) || !validId(message.task_id)) throw new Error('无效的动作或任务标识');
  const action = message.action;
  if (!action || typeof action.type !== 'string') throw new Error('动作内容缺失');
  if (message.session_id !== await sessionId()) return {id: message.id, task_id: message.task_id, state: 'blocked', error: '浏览器会话已改变，需重新核对标签归属'};
  if (action.type === 'reconcile') {
    if (!validId(action.request_id)) throw new Error('待核对动作标识无效');
    const previous = (await api.storage.local.get(`receipt:${action.request_id}`))[`receipt:${action.request_id}`];
    const tabs = await Promise.all((await ownedTabs(message.task_id)).map(id => api.tabs.get(id).catch(() => null)));
    return {id: message.id, task_id: message.task_id, state: 'completed', result: {receipt: previous ?? null,
      tabs: tabs.filter(Boolean).map(t => ({id: t.id, url: t.url, status: t.status}))}};
  }
  const existing = (await api.storage.local.get(`receipt:${message.id}`))[`receipt:${message.id}`];
  if (existing) return {...existing, state: existing.state === 'dispatching' || existing.session_id !== message.session_id ? 'unknown' : existing.state};
  const receipt = {id: message.id, task_id: message.task_id, session_id: message.session_id,
    action_type: action.type, state: 'dispatching', started_at: new Date().toISOString()};
  await saveReceipt(receipt);
  let mayHaveEffect = false;
  try {
    if (action.type === 'navigate') {
      const url = webUrl(action.url);
      if (!await api.permissions.contains({origins: [`${url.protocol}//${url.host}/*`]})) {
        return saveReceipt({...receipt, state: 'blocked', error: '请在扩展面板授权研究网页访问后创建新动作'});
      }
      mayHaveEffect = true;
      const tab = await api.tabs.create({url: url.href, active: false});
      await api.storage.local.set({[await tabKey(message.task_id)]: [...await ownedTabs(message.task_id), tab.id]});
      await waitForPage(tab.id);
      const current = await api.tabs.get(tab.id);
      receipt.result = {tab_id: tab.id, url: current.url, navigation_state: current.status};
    } else if (action.type === 'close_task') {
      const remaining = [];
      mayHaveEffect = true;
      for (const id of await ownedTabs(message.task_id)) {
        try { await api.tabs.remove(id); } catch { if (await api.tabs.get(id).catch(() => null)) remaining.push(id); }
      }
      await api.storage.local.set({[await tabKey(message.task_id)]: remaining});
      receipt.result = {remaining_tabs: remaining};
      if (remaining.length) receipt.state = 'unknown';
    } else {
      const tabs = await ownedTabs(message.task_id);
      if (!tabs.includes(action.tab_id)) return saveReceipt({...receipt, state: 'blocked', error: '只能操作当前任务创建的标签'});
      await waitForPage(action.tab_id);
      const tab = await api.tabs.get(action.tab_id);
      if (tab.status !== 'complete') return saveReceipt({...receipt, state: 'blocked', error: '页面仍在加载，请稍后重新读取'});
      webUrl(tab.url);
      mayHaveEffect = action.type !== 'snapshot';
      const results = await api.scripting.executeScript({target: {tabId: action.tab_id}, func: pageAction, args: [action]});
      const result = results[0]?.result;
      if (!result) throw new Error('没有取得页面动作回执');
      receipt.result = result;
      if (result.error) receipt.state = result.state ?? 'blocked';
    }
    receipt.state = receipt.state === 'dispatching' ? 'completed' : receipt.state;
    receipt.finished_at = new Date().toISOString();
    if (new TextEncoder().encode(JSON.stringify(receipt)).byteLength > 950000) {
      receipt.result = {error: '页面结果超过单条消息大小，请缩小分页范围'};
      receipt.state = 'blocked';
    }
    return saveReceipt(receipt);
  } catch (error) {
    return saveReceipt({...receipt, state: mayHaveEffect ? 'unknown' : 'blocked', error: error.message});
  }
}

// Runs in the extension's isolated world. No model-provided JavaScript is evaluated.
function pageAction(action) {
  const state = globalThis.__haopaperDocument ??= {id: crypto.randomUUID(), nodes: new Map(), sequence: 0};
  if (action.type === 'snapshot') {
    const text = document.body?.innerText ?? '';
    let offset = Math.min(text.length, Math.max(0, Math.trunc(Number(action.text_offset)) || 0));
    const length = Math.min(100000, Math.max(1, Number(action.text_length) || 60000));
    // Offsets use UTF-16, as browser DOM strings do. Never split a surrogate pair.
    if (offset > 0 && /[\uDC00-\uDFFF]/.test(text[offset] ?? '') && /[\uD800-\uDBFF]/.test(text[offset - 1])) offset--;
    let end = Math.min(text.length, offset + length);
    if (end < text.length && /[\uD800-\uDBFF]/.test(text[end - 1] ?? '') && /[\uDC00-\uDFFF]/.test(text[end])) end++;
    const elements = [...document.querySelectorAll('a[href],button,input,textarea,select,[role="button"],[contenteditable="true"]')];
    const nodeOffset = Math.max(0, Number(action.node_offset) || 0);
    const nodes = elements.slice(nodeOffset, nodeOffset + 250).map(element => {
      const ref = String(++state.sequence); state.nodes.set(ref, element);
      return {ref, tag: element.tagName.toLowerCase(), type: element.type ?? null,
        text: (element.getAttribute('aria-label') || element.innerText || element.getAttribute('placeholder') || '').slice(0, 250),
        href: element.tagName === 'A' ? element.href : null, disabled: Boolean(element.disabled)};
    });
    return {document_id: state.id, title: document.title, url: location.href, ready: document.readyState,
      text: text.slice(offset, end), text_offset: offset, text_total: text.length,
      next_text_offset: end < text.length ? end : null, nodes,
      next_node_offset: nodeOffset + 250 < elements.length ? nodeOffset + 250 : null};
  }
  if (action.document_id !== state.id) return {state: 'blocked', error: '页面已变化，请重新读取页面后再操作'};
  const element = state.nodes.get(String(action.ref));
  if (!element?.isConnected) return {state: 'blocked', error: '页面元素已失效，请重新读取页面'};
  if (action.type === 'click') {
    element.click(); return {clicked: true, document_id: state.id};
  }
  if (action.type === 'fill') {
    if (element.type === 'password' || /one-time-code|cc-/.test(element.autocomplete ?? '')) {
      return {state: 'blocked', error: '请在浏览器中手动完成登录或敏感表单'};
    }
    if (element instanceof HTMLInputElement || element instanceof HTMLTextAreaElement) {
      const prototype = element instanceof HTMLInputElement ? HTMLInputElement.prototype : HTMLTextAreaElement.prototype;
      Object.getOwnPropertyDescriptor(prototype, 'value').set.call(element, String(action.value ?? ''));
    } else if (element.isContentEditable) {
      element.textContent = String(action.value ?? '');
    } else return {state: 'blocked', error: '此元素不是可编辑文本字段'};
    element.dispatchEvent(new Event('input', {bubbles: true}));
    element.dispatchEvent(new Event('change', {bubbles: true}));
    return {filled: true, document_id: state.id};
  }
  return {state: 'blocked', error: '当前扩展不支持该动作'};
}

api.runtime.onMessage.addListener((message, sender, respond) => {
  if (sender.id !== api.runtime.id) return false;
  if (message.type === 'connect') { connect().then(respond, e => respond({state: 'error', message: e.message})); return true; }
  if (message.type === 'capabilities') { identity().then(hello => { if (port) port.postMessage({...hello, kind: 'capabilities'}); respond({updated: true}); }); return true; }
  if (message.type === 'status') { respond({...connection, extension_id: api.runtime.id}); return false; }
  return false;
});
api.runtime.onStartup.addListener(() => connect().catch(() => {}));
api.runtime.onInstalled.addListener(() => connect().catch(() => {}));
for (const event of [api.permissions.onAdded, api.permissions.onRemoved]) {
  event?.addListener(() => identity().then(hello => {if (port) port.postMessage({...hello, kind: 'capabilities'});}).catch(() => {}));
}
