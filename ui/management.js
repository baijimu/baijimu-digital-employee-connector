const notice = document.querySelector('#notice');
const employeeForm = document.querySelector('#employee-form');
const executionForm = document.querySelector('#execution-form');
const authorizationForm = document.querySelector('#authorization-form');
const worktree = executionForm.elements.gitWorktree;
const stopButton = document.querySelector('#employee-stop');
function describeMode() {
  document.querySelector('#directory-info').textContent = worktree.checked
    ? '选择有提交的 Git 仓库根目录。新会话从 HEAD 检出，仍使用设备的权限和凭据。工作树保留供您检查，不自动合并。'
    : '直接在所选目录执行，会修改其中的文件。请使用数字员工专用目录，避免与正在编辑的文件冲突。';
}
worktree.addEventListener('change', describeMode);
let busy = false;
let bound = false;
let workspaceChoices = [];
let workspacesLoaded = false;

function report(message, error = false) {
  notice.textContent = message;
  notice.dataset.error = String(error);
}

function lock(value) {
  busy = value;
  document.querySelectorAll('button:not(#employee-stop)').forEach(button => { button.disabled = value; });
  document.querySelector('#employee-fields').disabled = value;
  document.querySelector('[data-operation="accountRead"]').disabled = value || !bound;
  document.querySelector('#execution-fields').disabled = value || !bound;
  document.querySelector('#authorization-fields').disabled = value || !bound;
}

async function operation(name, payload, apply) {
  if (busy) return;
  lock(true);
  report('正在处理…');
  try {
    const result = await window.baijimuLocalApp.invoke(name, payload);
    if (apply) await apply(result);
    report('操作已完成。');
  } catch (error) {
    report(error instanceof Error ? error.message : String(error), true);
  } finally {
    lock(false);
  }
}

function render(state) {
  const employee = state.employee;
  bound = state.deviceBound === true;
  document.querySelector('#migration').hidden = bound || !employee;
  document.querySelector('#device-home').textContent = 'Codex 目录 · ' + state.codexHome;
  document.querySelector('#consent').hidden = bound;
  employeeForm.elements.confirmDevice.required = !bound;
  employeeForm.elements.confirmDevice.checked = false;
  if (bound && !document.querySelector('#account-status').dataset.loaded) {
    document.querySelector('#account-status').textContent = '可检查本机已有的 Codex 登录。';
  }
  document.querySelector('#safety').hidden = !bound;
  worktree.checked = employee?.gitWorktree ?? false;
  describeMode();
  const taskRoot = document.querySelector('#task-root');
  taskRoot.hidden = !employee?.gitWorktree;
  taskRoot.textContent = employee?.gitWorktree ? '工作树保存位置 · ' + state.taskRoot : '';
  document.querySelector('#registration-status').textContent = !bound
    ? '待本机确认' : employee.enabled ? '已绑定 · 已启用' : '已绑定 · 已停用';
  document.querySelector('#save-employee').textContent = bound ? '保存员工资料' : '绑定本机';
  employeeForm.elements.name.value = employee?.name ?? '';
  employeeForm.elements.description.value = employee?.description ?? '';
  employeeForm.elements.enabled.checked = bound ? employee.enabled : true;
  executionForm.elements.workingDirectory.value = employee?.workingDirectory ?? '';
  const workspaces = document.querySelector('#workspaces');
  workspaces.replaceChildren();
  const granted = new Set(employee?.authorizedWorkspaceIds ?? []);
  const choices = new Map(workspaceChoices.map(workspace => [workspace.workspaceId, workspace.name]));
  for (const id of granted) {
    if (!choices.has(id)) choices.set(id, `工作区 ${id}（${workspacesLoaded ? '当前账户不可访问，可撤销' : '已授权，尚未核对当前访问权'}）`);
  }
  for (const [id, name] of choices) {
    const label = document.createElement('label');
    label.className = 'checkbox';
    const checkbox = document.createElement('input');
    checkbox.type = 'checkbox';
    checkbox.name = 'workspaceId';
    checkbox.value = String(id);
    checkbox.checked = granted.has(id);
    const text = document.createElement('span');
    text.textContent = `${name} · ${id}`;
    label.append(checkbox, text);
    workspaces.append(label);
  }
  if (choices.size === 0) workspaces.textContent = workspacesLoaded
    ? '当前本机账号没有可授权的工作区。请先在客户端完成平台授权。'
    : '请读取当前本机账号可访问的工作区。';
}

stopButton.addEventListener('click', async () => {
  stopButton.disabled = true;
  try {
    const result = await window.baijimuLocalApp.invoke('employeeStop', {});
    render(result);
    document.querySelector('#account-status').textContent = '运行已停止，重新启用前可检查设备账号。';
    report('已停止接单并关闭数字员工的 Codex 进程。');
  } catch (error) {
    report(error instanceof Error ? error.message : String(error), true);
  } finally {
    stopButton.disabled = false;
  }
});

employeeForm.addEventListener('submit', event => {
  event.preventDefault();
  void operation(bound ? 'employeeUpdate' : 'employeeBind', {
    ...(!bound && { confirmDevice: employeeForm.elements.confirmDevice.checked }),
    name: employeeForm.elements.name.value.trim(),
    description: employeeForm.elements.description.value.trim(),
    enabled: employeeForm.elements.enabled.checked,
  }, render);
});

executionForm.addEventListener('submit', event => {
  event.preventDefault();
  void operation('employeeConfigure', {
    gitWorktree: worktree.checked,
    workingDirectory: executionForm.elements.workingDirectory.value.trim(),
  }, render);
});

authorizationForm.addEventListener('submit', event => {
  event.preventDefault();
  const authorizedWorkspaceIds = [...authorizationForm.querySelectorAll('input:checked')]
    .map(input => Number(input.value));
  if (authorizedWorkspaceIds.some(id => !Number.isSafeInteger(id) || id <= 0)) {
    report('工作区身份无法安全表示，请核对客户端和平台目录。', true);
    return;
  }
  void operation('employeeAuthorize', { authorizedWorkspaceIds }, render);
});

function account(result) {
  document.querySelector('#account-status').dataset.loaded = 'true';
  document.querySelector('#account-status').textContent = result.account
    ? `${result.account.email ?? result.account.type}${result.account.planType ? ` · ${result.account.planType}` : ''}`
    : '尚未登录';
}

document.querySelector('[data-operation="accountRead"]').addEventListener('click', () => {
  void operation('accountRead', undefined, account);
});

document.querySelector('[data-operation="employeeWorkspaces"]').addEventListener('click', () => {
  void operation('employeeWorkspaces', undefined, result => {
    workspaceChoices = result.workspaces;
    workspacesLoaded = true;
    return window.baijimuLocalApp.invoke('employeeState').then(render);
  });
});

if (window.baijimuLocalApp) {
  void operation('employeeState', undefined, render);
} else {
  report('管理界面需要通过本机百积木客户端打开。', true);
}
