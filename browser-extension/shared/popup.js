const api = globalThis.browser ?? globalThis.chrome;
const status = document.getElementById('status');
async function refresh() {
  const value = await api.runtime.sendMessage({type: 'status'});
  status.textContent = value.message ?? value.state;
  document.getElementById('extension-id').textContent = value.extension_id;
}
document.getElementById('connect').addEventListener('click', async () => {
  try { await api.runtime.sendMessage({type: 'connect'}); await refresh(); } catch (error) { status.textContent = error.message; }
});
document.getElementById('authorize').addEventListener('click', async () => {
  const granted = await api.permissions.request({origins: ['https://*/*', 'http://*/*']});
  if (granted) await api.runtime.sendMessage({type: 'capabilities'});
  status.textContent = granted ? '研究网页访问已授权，可连接桌面应用。' : '未授予网页权限，已有研究资料仍保留在桌面应用中。';
});
refresh().catch(error => { status.textContent = error.message; });
const timer = setInterval(() => refresh().catch(error => {status.textContent = error.message;}), 1000);
addEventListener('unload', () => clearInterval(timer));
