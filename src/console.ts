import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { AGENTS, describeQuota, durationSec, formatDuration, getSnapshot, listenSnapshots, skinUrl } from './shared';
import type { AgentId, AppSnapshot, Config, Task } from './shared';
import '../design/tokens.css';
import './console.css';

const agentIds = Object.keys(AGENTS) as AgentId[];
const stateNames = { work: '思考中', wait: '待确认', grin: '已完成' };

const tabs = { agents: '总控制台', dock: '外观与停靠', behavior: '交互与台词', adapters: '终端与适配' };
type Tab = keyof typeof tabs;
let activeTab: Tab = 'agents';
let quoteAgent: AgentId = 'antigravity';
let cliAgent: AgentId = 'codex';
let snapshot: AppSnapshot | undefined;
let renderedKey = '';

const mockForm = {
  agentId: 'antigravity' as AgentId,
  taskId: '',
  pid: '',
  title: '',
};

const root = document.querySelector<HTMLElement>('#settings-content')!;
const statusLine = document.querySelector<HTMLElement>('#settings-status')!;
const navigation = document.querySelectorAll<HTMLButtonElement>('[data-tab]');
const settingsWindow = getCurrentWindow();

function escapeText(value: string | number) {
  return String(value).replace(/[&<>"']/g, (character) => ({
    '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;',
  })[character]!);
}

function showStatus(message = '', error = false) {
  statusLine.textContent = message;
  statusLine.hidden = !message;
  statusLine.dataset.error = String(error);
}

async function request<T = void>(command: string, args?: Record<string, unknown>) {
  return invoke<T>(command, args).catch((error: unknown) => {
    showStatus(String(error), true);
    throw error;
  });
}

function durationLabel(task: Task) {
  return formatDuration(durationSec(task));
}

function settingRow(title: string, control: string, hint?: string) {
  return `<div class="setting-row">
    <div><div class="setting-label">${title}</div>${hint ? `<div class="setting-hint">${hint}</div>` : ''}</div>
    ${control}
  </div>`;
}

function toggle(label: string, key: string, checked: boolean) {
  return `<button type="button" class="switch ${checked ? 'on' : ''}" role="switch"
    aria-label="${label}" aria-checked="${checked}" data-toggle="${key}"></button>`;
}

function slider(label: string, key: string, value: number, min: number, max: number, unit: string) {
  return `<label class="range-wrap">
    <input type="range" aria-label="${label}" min="${min}" max="${max}" value="${value}" data-range="${key}" data-unit="${unit}" />
    <output class="mono-val">${value}${unit}</output>
  </label>`;
}

function segments(key: string, values: [string | number, string][], selected: string | number, disabled = false) {
  return `<div class="seg-group">${values.map(([value, label]) => `<button type="button"
    class="seg-btn ${value === selected ? 'active' : ''}" aria-pressed="${value === selected}"
    data-segment="${key}" data-value="${value}" ${disabled ? 'disabled' : ''}>${label}</button>`).join('')}</div>`;
}

function agentPicker(key: string, label: string, selected: AgentId) {
  return `<select class="field-select" aria-label="${label}" data-picker="${key}">
    ${agentIds.map((id) => `<option value="${id}" ${id === selected ? 'selected' : ''}>${AGENTS[id].name}</option>`).join('')}
  </select>`;
}

function renderAgentCards(view: AppSnapshot) {
  const { config, skins, tasks } = view;
  return `
    <h2 class="section-title">多 Agent 开关与多皮肤分身池</h2>
    ${config.agentOrder.map((id, index) => {
      const agent = AGENTS[id];
      const setting = config.agents[id];
      const pool = skins.filter((skin) => skin.agentId === id);
      const selected = pool.find((skin) => skin.id === setting.skinId) ?? pool[0];
      const avatar = skinUrl(selected, 'idle');
      const agentTasks = tasks.filter((task) => task.agentId === id);
      const running = agentTasks.filter((task) => task.state !== 'grin').length;
      return `<article class="panel-card">
        <div class="agent-card-top">
          <div class="agent-card-info">
            <div class="agent-thumb" aria-hidden="true">
              ${avatar ? `<img src="${escapeText(avatar)}" alt="" />` : agent.name[0]}
            </div>
            <div>
              <h3 class="agent-name">${agent.name}</h3>
              <div class="agent-desc">${agent.petName} · ${setting.enabled ? (running ? `${running} 个活跃任务` : '待机就绪') : '已关闭'}</div>
            </div>
          </div>
          <div class="agent-card-actions">
            <button type="button" class="action-btn" data-order-from="${id}" data-order-to="${config.agentOrder[index - 1] ?? ''}" aria-label="上移 ${agent.name}" ${index === 0 ? 'disabled' : ''}>↑</button>
            <button type="button" class="action-btn" data-order-from="${id}" data-order-to="${config.agentOrder[index + 1] ?? ''}" aria-label="下移 ${agent.name}" ${index + 1 === config.agentOrder.length ? 'disabled' : ''}>↓</button>
            ${toggle(`${agent.name} 桌宠`, `agent.${id}`, setting.enabled)}
          </div>
        </div>
        <div class="skin-strip">
          ${pool.map((skin) => `<button type="button" class="skin-chip ${selected?.id === skin.id ? 'active' : ''}"
              aria-pressed="${selected?.id === skin.id}" data-agent="${id}" data-skin="${escapeText(skin.id)}">
            <img src="${escapeText(skinUrl(skin, 'idle') ?? '')}" alt="" /><span>${escapeText(skin.name)}</span>
          </button>`).join('')}
          ${!pool.length ? '<span class="setting-hint">无本地皮肤</span>' : ''}
          <button class="skin-chip import-skin" type="button" data-import-skin="${id}">+ 导入皮肤</button>
        </div>
        ${agentTasks.length ? `<ul class="task-list" aria-label="${agent.name} 任务">
          ${agentTasks.map((task) => `<li class="task-row">
            <span title="${escapeText(task.title)}">${escapeText(task.title)} · ${escapeText(sourceLabel(task.source))}</span>
            <span>${stateNames[task.state]}</span>
            <span class="mono-val" data-task-timer="${escapeText(task.taskId)}">${durationLabel(task)}</span>
          </li>`).join('')}
        </ul>` : ''}
      </article>`;
    }).join('')}
    <article class="panel-card">
      ${settingRow('单 Agent 最大同屏桌宠数', slider('单 Agent 最大同屏桌宠数', 'maxPets', config.maxPets, 1, 8, ' 只'),
        '超出数量显示 +N 角标')}
    </article>`;
}

function sourceLabel(source: string) {
  if (source === 'cli') return 'CLI';
  if (source === 'desktop') return '桌面端';
  return source;
}

function renderDock({ dock }: Config, autostart: boolean) {
  const edges = [
    ['top', 'top', '上边缘 · 横排'],
    ['bottom', 'bottom', '下居中 · 横排'],
    ['bottom-right', 'br', '右下角 · 复位'],
    ['left', 'left', '左边缘 · 竖排'],
    ['right', 'right', '右边缘 · 竖排'],
  ];
  const selected = dock.edge === 'bottom' && dock.position === 1 ? 'bottom-right' : dock.edge;
  return `
    <h2 class="section-title">四边自由吸附</h2>
    <article class="panel-card">
      <div class="edge-monitor">
        <span class="setting-hint">选择停靠边缘，或直接拖动桌宠</span>
        ${edges.map(([edge, position, label]) => `<button type="button"
          class="edge-btn pos-${position} ${selected === edge ? 'active' : ''}" aria-pressed="${selected === edge}"
          data-edge="${edge}">${label}</button>`).join('')}
      </div>
    </article>
    <article class="panel-card">
      ${settingRow('桌宠尺寸', slider('桌宠尺寸', 'dock.size', dock.size, 64, 140, 'px'))}
      ${settingRow('整体不透明度', slider('整体不透明度', 'dock.opacity', dock.opacity, 40, 100, '%'))}
      ${settingRow('桌宠间距', slider('桌宠间距', 'dock.gap', dock.gap, 0, 32, 'px'))}
      ${settingRow('拖动单只桌宠互换位置', toggle('拖动单只桌宠互换位置', 'dock.dragReorder', dock.dragReorder),
        '关闭后，拖动任意桌宠会移动整队。也可在总控制台用 ↑ / ↓ 调整主宠顺序。')}
      ${settingRow('界面主题', segments('dock.theme', [['dark', '深色星幕'], ['light', '浅色云瓷']], dock.theme))}
      ${settingRow('待机呼吸微动', toggle('待机呼吸微动', 'dock.breathe', dock.breathe))}
      ${settingRow('吸附左边缘时自动镜像朝向内侧', toggle('左侧自动镜像', 'dock.mirrorLeft', dock.mirrorLeft))}
      ${settingRow('全屏应用自动隐身', toggle('全屏应用自动隐身', 'dock.hideFullscreen', dock.hideFullscreen))}
      ${settingRow('开机自动启动', toggle('开机自动启动', 'autostart', autostart), '登录桌面后自动启动 MoPet')}
    </article>`;
}

function quotaSummary(quotas: AppSnapshot['quotas']) {
  const labels = { disabled: '已关闭', loading: '查询中', ready: '可用', unavailable: '暂不可用', unsupported: '暂未接入' };
  return agentIds.map((id) => {
    const quota = quotas[id];
    const parts = [quota.note ?? labels[quota.status]];
    if (quota.fiveHour) parts.push(describeQuota('5h', quota.fiveHour));
    if (quota.weekly) parts.push(describeQuota('周', quota.weekly));
    if (quota.extraSummary) parts.push(quota.extraSummary);
    if (quota.updatedAt !== null) parts.push(`更新于 ${new Date(quota.updatedAt).toLocaleTimeString()}`);
    return `<div class="setting-hint"><strong>${AGENTS[id].name}</strong> · ${escapeText(parts.join(' · '))}</div>`;
  }).join('');
}

function renderBehavior({ config, quotas }: AppSnapshot) {
  const { behavior, agents: agentSettings, quota } = config;
  const quotes = agentSettings[quoteAgent].quotes;
  const periods = quota.showFiveHour ? (quota.showWeekly ? 'both' : 'five') : (quota.showWeekly ? 'week' : 'none');
  return `
    <h2 class="section-title">交互与思考计时</h2>
    <article class="panel-card">
      ${settingRow('信息框显示任务思考时长', toggle('显示任务思考时长', 'behavior.showTimer', behavior.showTimer),
        '思考中实时走表，等待时暂停，完成后定格')}
      ${settingRow('浮层自动收起倒计时', segments('behavior.autoHideSec', [[5, '5s'], [8, '8s'], [15, '15s'], [30, '30s'], [0, '手动']], behavior.autoHideSec ?? 0),
        '鼠标悬停时暂停倒计时')}
      ${settingRow('任务完成提醒', toggle('任务完成提醒', 'behavior.notifyComplete', behavior.notifyComplete))}
      ${settingRow('待确认提醒', toggle('待确认提醒', 'behavior.notifyWait', behavior.notifyWait))}
      ${settingRow('轻提示音', toggle('轻提示音', 'behavior.sound', behavior.sound))}
      ${settingRow('免打扰', toggle('免打扰', 'behavior.doNotDisturb', behavior.doNotDisturb), '暂停自动弹出提醒和提示音')}
    </article>
    <h2 class="section-title">用量与额度展示</h2>
    <article class="panel-card">
      ${settingRow('显示剩余额度', toggle('显示剩余额度', 'quota.enabled', quota.enabled), '关闭后停止额度查询并隐藏额度条')}
      ${settingRow('额度条显示窗口', segments('quotaWindows', [['both', '5h + 每周'], ['five', '仅 5 小时'], ['week', '仅每周']], periods, !quota.enabled))}
      ${settingRow('自动查询频率', segments('quota.pollIntervalSec', [[120, '每 2 分钟'], [300, '每 5 分钟'], [600, '每 10 分钟'], [0, '仅手动']], quota.pollIntervalSec, !quota.enabled))}
      <div class="setting-row"><div data-quota-summary>${quotaSummary(quotas)}</div>
      <button type="button" class="action-btn" data-refresh-quotas ${!quota.enabled || periods === 'none' ? 'disabled' : ''}>立即刷新</button></div>
    </article>
    <h2 class="section-title">彩蛋互动台词</h2>
    <article class="panel-card">
      <div class="setting-row">
        ${agentPicker('quotes', '台词所属 Agent', quoteAgent)}
        <button type="button" class="action-btn" data-reset-quotes>恢复默认</button>
      </div>
      ${quotes.length ? `<div class="quote-list">${quotes.map((quote, index) => `
        <form class="quote-item" data-quote-form="${index}">
          <input class="quote-input" aria-label="台词 ${index + 1}" value="${escapeText(quote)}" required maxlength="200" />
          <button type="submit" class="action-btn">保存</button>
          <button type="button" class="action-btn" data-remove-quote="${index}" aria-label="删除台词 ${index + 1}">×</button>
        </form>`).join('')}</div>` : '<span class="setting-hint">使用角色的默认台词</span>'}
      <form class="quote-input-row" data-quote-form="add">
        <input class="quote-input" aria-label="新台词" placeholder="输入新的互动台词" required maxlength="200" />
        <button type="submit" class="action-btn call-to-action">添加</button>
      </form>
    </article>`;
}

const adapterLabels = {
  starting: '启动中', watching: '监听中', missing: '未找到会话目录', unavailable: '读取失败',
};

function renderAdapters({ config, tasks: allTasks, adapters }: AppSnapshot) {
  const settings = config.agents[cliAgent];
  const tasks = allTasks.filter((task) => task.taskId.startsWith('mock-'));
  const selectedTask = tasks.find((task) => task.taskId === mockForm.taskId) ?? tasks[0];
  mockForm.taskId = selectedTask?.taskId ?? '';
  const badge = (source: typeof adapters.codex) => `<span class="phase-pill">${adapterLabels[source.status]}</span>`;
  return `
    <h2 class="section-title">Linux X11 与终端 CLI</h2>
    <article class="panel-card">
      ${settingRow('Antigravity 本地状态适配器', badge(adapters.antigravity), `${adapters.antigravity.active} 个活跃会话`)}
      ${settingRow('Codex Desktop 与终端 CLI', badge(adapters.codex), `${adapters.codex.active} 个活跃会话`)}
      ${settingRow('Claude Code 本地状态适配器', badge(adapters.claude), `${adapters.claude.active} 个活跃会话`)}
      ${settingRow('DeepSeek Harness 本地状态适配器', badge(adapters.deepseek), `${adapters.deepseek.active} 个活跃会话`)}
      ${settingRow('本地事件接收口', `<span class="mono-val">${escapeText(adapters.httpAddress ?? '未启动')}</span>`)}
    </article>
    <h2 class="section-title">窗口匹配偏好</h2>
    <article class="panel-card">
      <form class="adapter-fields" id="adapter-form">
        ${agentPicker('cli', '终端偏好所属 Agent', cliAgent)}
        <label class="edit-field">
          <span class="setting-label">自定义启动命令</span>
          <input class="quote-input" name="launchCommand" autocomplete="off" value="${escapeText(settings.launchCommand)}" />
        </label>
        <label class="edit-field">
          <span class="setting-label">终端窗口标题关键字</span>
          <input class="quote-input" name="terminalMatch" autocomplete="off" value="${escapeText(settings.terminalMatch)}" />
        </label>
        <div class="inline-actions">
          <button type="submit" class="action-btn">保存偏好</button>
          <span class="setting-hint">任务卡找不到对应窗口时使用启动命令</span>
        </div>
      </form>
    </article>
    <h2 class="section-title">开发模拟事件</h2>
    <article class="panel-card">
      ${settingRow('模拟适配器', toggle('模拟适配器', 'mockEnabled', config.mockEnabled), '使用本地示例任务验证分身与提醒。请在总控制台开启对应桌宠。')}
      <fieldset class="simulator" ${config.mockEnabled ? '' : 'disabled'}>
        <div class="form-columns">
          ${agentPicker('mock', '模拟任务所属 Agent', mockForm.agentId)}
          <label class="edit-field">
            <span class="setting-label">目标窗口标题</span>
            <input class="quote-input" data-mock-field="title" autocomplete="off" placeholder="可选" value="${escapeText(mockForm.title)}" />
          </label>
          <label class="edit-field">
            <span class="setting-label">目标进程 PID</span>
            <input class="quote-input" type="number" step="1" min="1" inputmode="numeric" data-mock-field="pid" placeholder="可选" value="${escapeText(mockForm.pid)}" />
          </label>
        </div>
        <button type="button" class="action-btn call-to-action" data-sim="spawn">新增模拟任务</button>
        <div class="inline-actions">
          <select class="field-select task-select" aria-label="要更新的模拟任务" data-picker="task" ${tasks.length ? '' : 'disabled'}>
            ${tasks.length ? tasks.map((task) => `<option value="${escapeText(task.taskId)}" ${task.taskId === mockForm.taskId ? 'selected' : ''}>
              ${escapeText(AGENTS[task.agentId].name)} · ${escapeText(task.title)}
            </option>`).join('') : '<option>暂无模拟任务</option>'}
          </select>
          <div class="sim-actions">
            <button type="button" class="action-btn" data-sim="wait" ${tasks.length ? '' : 'disabled'}>待确认</button>
            <button type="button" class="action-btn" data-sim="resume" ${tasks.length ? '' : 'disabled'}>继续思考</button>
            <button type="button" class="action-btn" data-sim="complete" ${tasks.length ? '' : 'disabled'}>完成</button>
            <button type="button" class="action-btn" data-sim="clear" ${tasks.length ? '' : 'disabled'}>清空任务</button>
          </div>
        </div>
      </fieldset>
    </article>`;
}

function render(force = false) {
  if (!snapshot) return;
  const { config, tasks, skins } = snapshot;
  document.documentElement.dataset.theme = config.dock.theme;
  const sectionState = {
    agents: [config.agents, config.agentOrder, config.maxPets, tasks, skins],
    dock: [config.dock, snapshot.autostart],
    behavior: [config.behavior, config.quota, quoteAgent, config.agents[quoteAgent].quotes],
    adapters: [cliAgent, config.agents[cliAgent], config.mockEnabled, snapshot.adapters,
      tasks.filter((task) => task.taskId.startsWith('mock-')).map((task) => task.taskId)],
  };
  const key = JSON.stringify([activeTab, sectionState[activeTab]]);
  if (key === renderedKey && !force) {
    const summary = root.querySelector<HTMLElement>('[data-quota-summary]');
    if (summary) {
      const content = quotaSummary(snapshot.quotas);
      if (summary.innerHTML !== content) summary.innerHTML = content;
    }
    return;
  }
  const scroll = root.scrollTop;
  renderedKey = key;
  root.setAttribute('aria-label', tabs[activeTab]);
  root.innerHTML = {
    agents: () => renderAgentCards(snapshot!),
    dock: () => renderDock(config, snapshot!.autostart),
    behavior: () => renderBehavior(snapshot!),
    adapters: () => renderAdapters(snapshot!),
  }[activeTab]();
  root.scrollTop = scroll;
}

function acceptSnapshot(value: AppSnapshot) {
  snapshot = value;
  render();
}

async function save(patch: Record<string, unknown>) {
  // IPC updates are merged on the backend so changes from the dock and
  // console can be applied independently.
  await request('update_config', { patch });
}

function saveKey(key: string, value: string | number | boolean) {
  const [group, property] = key.split('.');
  return save(property ? { [group]: { [property]: value } } : { [group]: value });
}

function agentPatch(id: AgentId, patch: Partial<Config['agents'][AgentId]>) {
  return save({ agents: { [id]: patch } });
}

async function changeSetting(button: HTMLButtonElement) {
  if (!snapshot) return;
  const { config } = snapshot;
  const { toggle: key, segment, value, edge, skin, agent, importSkin, removeQuote, sim, orderFrom, orderTo } = button.dataset;
  if (orderFrom && orderTo) {
    await request('swap_agents', { from: orderFrom, to: orderTo });
  } else if (key) {
    const enabled = button.getAttribute('aria-checked') !== 'true';
    if (key === 'autostart') await request<boolean>('set_autostart', { enabled });
    else if (key.startsWith('agent.')) await agentPatch(key.slice(6) as AgentId, { enabled });
    else await saveKey(key, enabled);
  } else if (segment === 'quotaWindows') {
    await save({ quota: { showFiveHour: value !== 'week', showWeekly: value !== 'five' } });
  } else if (segment && value !== undefined) {
    await saveKey(segment, segment === 'dock.theme' ? value : Number(value));
  } else if (edge) {
    await save({ dock: { edge: edge === 'bottom-right' ? 'bottom' : edge, position: edge === 'bottom-right' ? 1 : 0.5 } });
  } else if (skin && agent) {
    await agentPatch(agent as AgentId, { skinId: skin });
  } else if (importSkin) {
    await request('import_skin', { agentId: importSkin });
  } else if (removeQuote !== undefined) {
    await agentPatch(quoteAgent, { quotes: config.agents[quoteAgent].quotes.filter((_, index) => index !== Number(removeQuote)) });
  } else if (button.hasAttribute('data-reset-quotes')) {
    await request('reset_quotes', { agentId: quoteAgent });
  } else if (button.hasAttribute('data-refresh-quotas')) {
    if (await request<boolean>('refresh_quotas')) showStatus('已请求刷新额度');
  } else if (sim) {
    await simulate(sim);
  }
}

async function simulate(action: string) {
  if (action !== 'spawn') {
    await request('mock_event', { action, taskId: action === 'clear' ? undefined : mockForm.taskId || undefined });
    return;
  }
  const pid = mockForm.pid ? Number(mockForm.pid) : undefined;
  if (pid !== undefined && (!Number.isInteger(pid) || pid < 1 || pid > 4294967295)) {
    showStatus('请输入有效的进程 PID', true);
    return;
  }
  await request('mock_event', { action, agentId: mockForm.agentId, pid, title: mockForm.title.trim() || undefined });
}

navigation.forEach((button) => {
  button.addEventListener('click', () => {
    activeTab = button.dataset.tab as Tab;
    navigation.forEach((item) => {
      item.classList.toggle('active', item === button);
      if (item === button) item.setAttribute('aria-current', 'page');
      else item.removeAttribute('aria-current');
    });
    root.scrollTop = 0;
    showStatus();
    render();
  });
});
navigation[0]?.classList.add('active');

root.addEventListener('click', (event) => {
  const button = (event.target as Element).closest<HTMLButtonElement>('button');
  if (!button || button.type === 'submit') return;
  showStatus();
  void changeSetting(button).catch(() => render(true));
});

root.addEventListener('input', (event) => {
  const input = event.target as HTMLInputElement;
  if (input.dataset.range && input.nextElementSibling) {
    input.nextElementSibling.textContent = `${input.value}${input.dataset.unit}`;
  }
  if (input.dataset.mockField === 'pid') mockForm.pid = input.value;
  if (input.dataset.mockField === 'title') mockForm.title = input.value;
});

root.addEventListener('change', (event) => {
  const input = event.target as HTMLInputElement | HTMLSelectElement;
  if (input.dataset.range) {
    void saveKey(input.dataset.range, Number(input.value)).catch(() => render(true));
  }
  switch (input.dataset.picker) {
    case 'quotes': quoteAgent = input.value as AgentId; render(); break;
    case 'cli': cliAgent = input.value as AgentId; render(); break;
    case 'mock': mockForm.agentId = input.value as AgentId; break;
    case 'task': mockForm.taskId = input.value; break;
  }
});

root.addEventListener('submit', (event) => {
  event.preventDefault();
  const form = event.target as HTMLFormElement;
  if (!snapshot) return;
  showStatus();
  if (form.id === 'adapter-form') {
    const fields = new FormData(form);
    void agentPatch(cliAgent, {
      launchCommand: String(fields.get('launchCommand') ?? '').trim(),
      terminalMatch: String(fields.get('terminalMatch') ?? '').trim(),
    }).then(() => showStatus('已保存窗口匹配偏好')).catch(() => {});
    return;
  }
  const index = form.dataset.quoteForm;
  if (index === undefined) return;
  const value = form.querySelector('input')?.value.trim();
  if (!value) return;
  const quotes = [...snapshot.config.agents[quoteAgent].quotes];
  if (index === 'add') quotes.push(value);
  else quotes[Number(index)] = value;
  void agentPatch(quoteAgent, { quotes }).catch(() => {});
});

document.querySelector('.win-titlebar')?.addEventListener('mousedown', (event) => {
  const mouseEvent = event as MouseEvent;
  if (mouseEvent.button || (event.target as Element).closest('button')) return;
  void settingsWindow.startDragging().catch((error: unknown) => showStatus(String(error), true));
});
function close() {
  void settingsWindow.hide().catch((error: unknown) => showStatus(String(error), true));
}
document.querySelector('#close-settings')?.addEventListener('click', close);
document.addEventListener('keydown', (event) => {
  if (event.key === 'Escape') close();
});

window.setInterval(() => {
  for (const timer of root.querySelectorAll<HTMLElement>('[data-task-timer]')) {
    const task = snapshot?.tasks.find((item) => item.taskId === timer.dataset.taskTimer);
    if (task) timer.textContent = durationLabel(task);
  }
}, 1000);

void (async () => {
  try {
    void invoke('size_console', { pixelRatio: window.devicePixelRatio }).catch(console.error);
    await Promise.all([
      listenSnapshots(acceptSnapshot),
      listen<string>('mopet:skin-error', ({ payload }) => showStatus(payload, true)),
    ]);
    acceptSnapshot(await getSnapshot());
  } catch (error) {
    root.textContent = '无法读取设置';
    showStatus(String(error), true);
  }
})();
