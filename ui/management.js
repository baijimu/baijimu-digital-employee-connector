const el = id => document.getElementById(id);
let generation = 0;

function render(state) {
  const {confirmed, enabled, appServer} = state;
  el('state').textContent = !confirmed ? '等待本机确认' : enabled ? '已启用' : '已暂停接单';
  el('state').dataset.enabled = String(enabled);
  el('summary').textContent = !confirmed ? '首次使用或升级后，需要确认新的访问范围。'
    : enabled ? '本机按平台设备权限接收任务。' : '恢复后可继续使用已有会话。';
  el('consent').hidden = confirmed;
  el('controls').hidden = !confirmed;
  el('stop-info').hidden = !confirmed;
  el('pause').hidden = !enabled;
  el('check').hidden = !confirmed;
  el('home').textContent = state.workingDirectory || state.homeError;
  el('enable').hidden = Boolean(state.homeError);
  el('resume').hidden = enabled || Boolean(state.homeError);
  if (state.homeError) el('summary').textContent = '主目录不可用。请检查设备环境后刷新状态。';
  el('codex-home').textContent = state.codexHome;
  el('process').textContent = appServer.running
    ? (appServer.initialized ? '运行中' : '启动中') : '未运行，按需启动';
  if (!appServer.running) el('account').textContent = '尚未检查';
}

function report(message) {
  el('notice').textContent = message;
  el('notice').hidden = !message;
}

async function run(operation, payload = {}) {
  // An emergency stop may supersede an in-flight diagnostic request.
  const current = ++generation;
  document.querySelectorAll('button').forEach(button => {
    button.disabled = button.id !== 'stop' || operation === 'employeeStop';
  });
  report('');
  try {
    const result = await window.baijimuLocalApp.invoke(operation, payload);
    if (current !== generation) return;
    if (operation === 'accountRead') {
      const state = await window.baijimuLocalApp.invoke('employeeState', {});
      if (current !== generation) return;
      render(state);
      el('account').textContent = result.account
        ? [result.account.email || result.account.type, result.account.planType].filter(Boolean).join(' · ')
        : '未检测到登录信息';
    } else {
      render(result);
    }
  } catch (error) {
    if (current === generation) report(error instanceof Error ? error.message : String(error));
  } finally {
    if (current === generation) document.querySelectorAll('button').forEach(button => { button.disabled = false; });
  }
}

if (window.baijimuLocalApp) {
  for (const [button, operation] of Object.entries({
    refresh: 'employeeState', pause: 'employeePause', resume: 'employeeResume',
    stop: 'employeeStop', check: 'accountRead',
  })) el(button).addEventListener('click', () => run(operation));
  el('enable').addEventListener('click', () => run('employeeEnable', {confirmDevice: true}));
  void run('employeeState');
} else {
  el('state').textContent = '无法连接本机客户端';
  el('refresh').disabled = true;
  report('请从本机百积木客户端打开此页面。');
}
