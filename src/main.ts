import { invoke } from '@tauri-apps/api/core';
import {
  AGENTS, durationSec, formatDuration, getSnapshot, listenSnapshots, skinUrl,
  type AgentId, type AppSnapshot, type Edge, type Frame, type Pet, type Skin, type Task,
} from './shared';
import '../design/tokens.css';
import './overlay.css';

type Region = { x: number; y: number; width: number; height: number };
type RegionPayload = { regions: Region[]; viewportWidth: number; viewportHeight: number };
type DockPosition = { edge: Edge; position: number };
type Popover = { petId: string; stage: 'info' | 'quote'; quote?: string; signature?: string };
type PetView = {
  element: HTMLDivElement;
  button: HTMLButtonElement;
  sprite: HTMLSpanElement;
  image: HTMLImageElement;
  fallback: HTMLSpanElement;
  badge: HTMLSpanElement;
  overflow: HTMLSpanElement;
  pet: Pet;
  skin?: Skin;
  frameUrl?: string;
  pokeTimeout?: number;
  retiring?: boolean;
};
type Drag = {
  pointerId: number;
  button: HTMLButtonElement;
  startX: number;
  startY: number;
  startLeft: number;
  startTop: number;
  moving: boolean;
};

const dock = document.querySelector<HTMLDivElement>('#mopet-dock')!;
const popover = document.querySelector<HTMLDivElement>('#pet-popover')!;
const feedback = document.querySelector<HTMLOutputElement>('#focus-feedback')!;
const pets = new Map<string, PetView>();
const quoteIndex = new Map<AgentId, number>();
const states = { idle: '待机', work: '思考中', wait: '待确认', grin: '已完成' };
let snapshot: AppSnapshot | undefined;
let active: Popover | undefined;
let countdown: Animation | undefined;
let pendingPosition: DockPosition | undefined;
let drag: Drag | undefined;
let skipClick = false;
let focusPending = false;
let feedbackTimer: number | undefined;
let audio: AudioContext | undefined;
let regionFrame = 0;
let pendingRegions: RegionPayload | undefined;
let inputUpdateRunning = false;
let previousRegions = '';

function element<K extends keyof HTMLElementTagNameMap>(
  tag: K, className: string, content?: string,
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  node.className = className;
  if (content !== undefined) node.textContent = content;
  return node;
}

function applyAccent(node: HTMLElement, agentId: AgentId) {
  node.style.setProperty('--agent-color', `var(--mp-agent-${agentId})`);
  node.style.setProperty('--agent-color-2', `var(--mp-agent-${agentId}-2)`);
  node.style.setProperty('--agent-soft', `var(--mp-agent-${agentId}-soft)`);
  node.style.setProperty('--agent-border', `var(--mp-agent-${agentId}-border)`);
}

function clamp(value: number, min: number, max: number) {
  return Math.min(Math.max(min, value), Math.max(min, max));
}

function isVertical(edge: Edge) {
  return edge === 'left' || edge === 'right';
}

function placeDock() {
  if (!snapshot || drag?.moving) return;
  const { size, gap } = snapshot.config.dock;
  const { edge, position } = pendingPosition ?? snapshot.config.dock;
  dock.dataset.edge = edge;
  const vertical = isVertical(edge);
  const count = Math.max(1, dock.childElementCount);
  const space = vertical ? innerHeight : innerWidth;
  const fittedGap = Math.min(gap, space / (count * 4));
  const fittedSize = Math.min(size, (space - fittedGap * (count - 1)) / count);
  dock.style.setProperty('--pet-size', `${fittedSize}px`);
  dock.style.setProperty('--mp-pet-gap', `${fittedGap}px`);
  const bounds = dock.getBoundingClientRect();
  const width = innerWidth - bounds.width;
  const height = innerHeight - bounds.height;
  dock.style.left = `${vertical ? (edge === 'left' ? 0 : width) : width * position}px`;
  dock.style.top = `${vertical ? height * position : (edge === 'top' ? 0 : height)}px`;
}

function placePopover() {
  if (!active || popover.hidden || !snapshot) return;
  const view = pets.get(active.petId);
  if (!view) return;
  const { edge } = pendingPosition ?? snapshot.config.dock;
  const bounds = view.element.getBoundingClientRect();
  const { offsetWidth: width, offsetHeight: height } = popover;
  const gap = 10;
  const alignedX = bounds.right - width + 4;
  const alignedY = bounds.bottom - height - 4;
  const x = edge === 'left' ? bounds.right + gap : edge === 'right' ? bounds.left - width - gap : alignedX;
  const y = edge === 'top' ? bounds.bottom + gap : edge === 'bottom' ? bounds.top - height - gap : alignedY;
  popover.dataset.edge = edge;
  popover.style.left = `${clamp(x, 6, innerWidth - width - 6)}px`;
  popover.style.top = `${clamp(y, 6, innerHeight - height - 6)}px`;
}

function logicalRegion(node: HTMLElement): Region {
  const bounds = node.getBoundingClientRect();
  const x = Math.max(0, Math.floor(bounds.left));
  const y = Math.max(0, Math.floor(bounds.top));
  return {
    x, y,
    width: Math.max(0, Math.min(innerWidth, Math.ceil(bounds.right)) - x),
    height: Math.max(0, Math.min(innerHeight, Math.ceil(bounds.bottom)) - y),
  };
}

async function sendInputRegions() {
  if (inputUpdateRunning) return;
  inputUpdateRunning = true;
  try {
    while (pendingRegions) {
      const payload = pendingRegions;
      pendingRegions = undefined;
      const key = JSON.stringify(payload);
      if (key === previousRegions) continue;
      try {
        await invoke('set_input_regions', payload);
        previousRegions = key;
      } catch (error) {
        console.error('Unable to apply MoPet input region:', error);
      }
    }
  } finally {
    inputUpdateRunning = false;
  }
}

function queueInputRegions() {
  if (regionFrame) return;
  regionFrame = requestAnimationFrame(() => {
    regionFrame = 0;
    let regions: Region[];
    if (drag?.moving) {
      regions = [{ x: 0, y: 0, width: innerWidth, height: innerHeight }];
    } else {
      const targets = [...pets.values()]
        .filter((view) => !view.retiring && !dock.hidden)
        .map(({ button }) => button as HTMLElement);
      if (!popover.hidden) targets.push(popover);
      regions = targets.map(logicalRegion).filter(({ width, height }) => width > 0 && height > 0);
    }
    pendingRegions = { regions, viewportWidth: innerWidth, viewportHeight: innerHeight };
    void sendInputRegions();
  });
}

function feedbackMessage(message: string) {
  clearTimeout(feedbackTimer);
  feedback.value = message;
  feedback.hidden = false;
  feedbackTimer = window.setTimeout(() => { feedback.hidden = true; }, 2800);
}

function unlockSound() {
  if (!snapshot?.config.behavior.sound) return;
  try {
    audio ??= new AudioContext();
    if (audio.state === 'suspended') void audio.resume().catch(() => {});
  } catch {
    // The frame, animation and info card remain available without audio output.
  }
}

function playChime(frequency: number) {
  if (audio?.state !== 'running' || !snapshot?.config.behavior.sound) return;
  const now = audio.currentTime;
  const oscillator = audio.createOscillator();
  const volume = audio.createGain();
  oscillator.type = 'sine';
  oscillator.frequency.setValueAtTime(frequency, now);
  volume.gain.setValueAtTime(0.035, now);
  volume.gain.exponentialRampToValueAtTime(0.001, now + 0.12);
  oscillator.connect(volume).connect(audio.destination);
  oscillator.start(now);
  oscillator.stop(now + 0.13);
}

function createPet(pet: Pet): PetView {
  const slot = element('div', 'pet-slot entering');
  applyAccent(slot, pet.agentId);
  const button = element('button', 'pet-button');
  button.type = 'button';
  const figure = element('span', 'pet-figure');
  const sprite = element('span', 'pet-sprite-wrap');
  const image = element('img', 'pet-img');
  image.alt = '';
  image.draggable = false;
  const fallback = element('span', 'pet-fallback pet-img');
  fallback.setAttribute('aria-hidden', 'true');
  const badge = element('span', 'clone-badge');
  const overflow = element('span', 'clone-badge overflow-badge');
  sprite.append(image, fallback);
  figure.append(sprite);
  button.append(figure);
  slot.append(element('span', 'pet-aura'), badge, overflow, button);

  const view = { element: slot, button, sprite, image, fallback, badge, overflow, pet };
  button.addEventListener('pointerdown', beginDrag);
  button.addEventListener('pointermove', moveDrag);
  button.addEventListener('pointerup', (event) => endDrag(event, true));
  button.addEventListener('pointercancel', (event) => endDrag(event, false));
  button.addEventListener('lostpointercapture', (event) => endDrag(event, false));
  button.addEventListener('click', (event) => {
    if (skipClick && event.detail > 0) return;
    poke(view);
  });
  button.addEventListener('contextmenu', (event) => {
    event.preventDefault();
    closePopover();
    void invoke('open_console').catch((error) => feedbackMessage(String(error)));
  });
  image.addEventListener('error', () => {
    image.hidden = true;
    fallback.hidden = false;
  });
  return view;
}

function paintFrame(view: PetView, frame: Frame) {
  const url = skinUrl(view.skin, frame);
  if (view.frameUrl !== url) {
    view.frameUrl = url;
    if (url) view.image.src = url;
    else view.image.removeAttribute('src');
    view.image.hidden = !url;
    view.fallback.hidden = Boolean(url);
  } else if (!url) {
    view.image.hidden = true;
    view.fallback.hidden = false;
  }
  view.fallback.textContent = { idle: '◕‿◕', work: '◔‿◔', wait: '◕︵◕', grin: '◠▽◠', xd: '＞ᴗ＜' }[frame];
}

function paintPet(view: PetView, pet: Pet, skin: Skin | undefined) {
  view.pet = pet;
  view.skin = skin;
  const state = pet.task?.state ?? 'idle';
  view.element.dataset.state = state;
  view.button.setAttribute('aria-label', `${AGENTS[pet.agentId].petName} · ${states[state]}`);
  view.badge.hidden = pet.badge == null;
  view.badge.textContent = pet.badge == null ? '' : `#${pet.badge}`;
  view.overflow.hidden = !pet.overflowCount;
  view.overflow.textContent = pet.overflowCount ? `+${pet.overflowCount}` : '';
  const motion = state === 'idle' && snapshot?.config.dock.breathe ? 'breathe' : state;
  const motionClasses = ['breathe', 'work', 'wait', 'grin'];
  for (const name of motionClasses) view.sprite.classList.toggle(`anim-${name}`, motion === name);
  paintFrame(view, view.pokeTimeout === undefined ? state : 'xd');
}

function beginDrag(event: PointerEvent) {
  if (event.button !== 0 || drag) return;
  const button = event.currentTarget as HTMLButtonElement;
  const bounds = dock.getBoundingClientRect();
  drag = {
    pointerId: event.pointerId, button, startX: event.clientX, startY: event.clientY,
    startLeft: bounds.left, startTop: bounds.top, moving: false,
  };
  button.setPointerCapture(event.pointerId);
}

function moveDrag(event: PointerEvent) {
  if (!drag || event.pointerId !== drag.pointerId) return;
  const dx = event.clientX - drag.startX;
  const dy = event.clientY - drag.startY;
  if (!drag.moving) {
    if (Math.hypot(dx, dy) <= 6) return;
    drag.moving = true;
    dock.classList.add('dragging');
    closePopover();
  }
  dock.style.left = `${clamp(drag.startLeft + dx, 0, innerWidth - dock.offsetWidth)}px`;
  dock.style.top = `${clamp(drag.startTop + dy, 0, innerHeight - dock.offsetHeight)}px`;
  queueInputRegions();
}

function endDrag(event: PointerEvent, snap: boolean) {
  if (!drag || event.pointerId !== drag.pointerId) return;
  const ended = drag;
  drag = undefined;
  dock.classList.remove('dragging');
  if (ended.button.hasPointerCapture(event.pointerId)) ended.button.releasePointerCapture(event.pointerId);
  if (!ended.moving) return;
  skipClick = true;
  window.setTimeout(() => { skipClick = false; }, 0);

  if (snap) {
    const choices: [Edge, number][] = [
      ['bottom', innerHeight - event.clientY], ['right', innerWidth - event.clientX],
      ['left', event.clientX], ['top', event.clientY],
    ];
    const [edge] = choices.reduce((nearest, current) => current[1] < nearest[1] ? current : nearest);
    const next = { edge, position: 0.5 };
    pendingPosition = next;
    placeDock();
    const vertical = isVertical(edge);
    const size = vertical ? dock.offsetHeight : dock.offsetWidth;
    const space = vertical ? innerHeight : innerWidth;
    const point = vertical ? event.clientY : event.clientX;
    next.position = clamp((point - size / 2) / Math.max(1, space - size), 0, 1);
    void invoke('set_dock', { ...next })
      .catch((error) => feedbackMessage(String(error)))
      .finally(() => {
        if (pendingPosition !== next) return;
        pendingPosition = undefined;
        placeDock();
        placePopover();
        queueInputRegions();
      });
  }
  placeDock();
  queueInputRegions();
}

function poke(view: PetView) {
  if (view.retiring) return;
  unlockSound();
  if (!snapshot?.config.behavior.doNotDisturb) playChime(680);
  clearTimeout(view.pokeTimeout);
  paintFrame(view, 'xd');
  view.sprite.classList.remove('poking');
  // Restart the same keyframe when consecutive clicks are closer than one bounce.
  void view.sprite.offsetWidth;
  view.sprite.classList.add('poking');
  view.pokeTimeout = window.setTimeout(() => {
    view.pokeTimeout = undefined;
    view.sprite.classList.remove('poking');
    paintFrame(view, view.pet.task?.state ?? 'idle');
  }, 340);

  const reduceMotion = matchMedia('(prefers-reduced-motion: reduce)').matches;
  if (!reduceMotion) {
    for (const [index, mark] of ['✦', '♥', '♪', '✧'].entries()) {
      const particle = element('span', 'particle', mark);
      particle.style.setProperty('--tx', `${(index - 1.5) * 18}px`);
      particle.style.setProperty('--ty', `${-29 - (index % 3) * 7}px`);
      particle.style.color = 'var(--agent-color)';
      particle.addEventListener('animationend', () => particle.remove(), { once: true });
      view.element.append(particle);
    }
  }

  if (active?.petId !== view.pet.id) {
    openPopover(view, 'info');
  } else if (active.stage === 'info') {
    openPopover(view, 'quote');
  } else {
    closePopover();
  }
}

function closePopover() {
  active = undefined;
  countdown?.cancel();
  countdown = undefined;
  popover.hidden = true;
  popover.classList.remove('opening');
  popover.replaceChildren();
  queueInputRegions();
}

function openPopover(view: PetView, stage: Popover['stage']) {
  closePopover();
  active = { petId: view.pet.id, stage };
  if (stage === 'quote') {
    const agent = view.pet.agentId;
    const quotes = snapshot?.config.agents[agent].quotes.filter((quote) => quote.trim());
    const index = quoteIndex.get(agent) ?? 0;
    active.quote = quotes?.length ? quotes[index % quotes.length] : '摸摸头，继续一起工作吧 ✦';
    quoteIndex.set(agent, index + 1);
  }
  popover.classList.add('opening');
  popover.addEventListener('animationend', () => popover.classList.remove('opening'), { once: true });
  renderPopover();
}

function startCountdown(line: HTMLDivElement, milliseconds: number) {
  countdown?.cancel();
  countdown = undefined;
  if (!milliseconds) {
    line.hidden = true;
    return;
  }
  const animation = line.animate([
    { transform: 'scaleX(1)' }, { transform: 'scaleX(0)' },
  ], { duration: milliseconds, fill: 'forwards' });
  countdown = animation;
  if (popover.matches(':hover')) animation.pause();
  animation.onfinish = () => {
    if (countdown === animation) closePopover();
  };
}

function timerText(task: Task) {
  const time = formatDuration(durationSec(task));
  return task.state === 'grin' ? `耗时 ${time}` : time;
}

function contextRow(context: number) {
  const pct = clamp(Math.round(context), 0, 100);
  const row = element('div', 'metrics-strips');
  const bar = element('div', 'hbar-row');
  const summary = element('span', 'hbar-label', '上下文');
  const track = element('div', 'hbar-track');
  const fill = element('div', pct >= 90 ? 'hbar-fill high' : pct >= 75 ? 'hbar-fill warn' : 'hbar-fill');
  track.setAttribute('aria-hidden', 'true');
  fill.style.width = `${pct}%`;
  track.append(fill);
  bar.append(summary, track, element('span', 'hbar-val', `${pct}%`));
  row.append(bar);
  return row;
}

function infoCard(view: PetView, showTimer: boolean) {
  const { pet } = view;
  const task = pet.task;
  const state = task?.state ?? 'idle';
  const card = element('div', 'info-card');
  card.dataset.state = state;
  const head = element('div', 'card-header');
  const identity = element('div', 'agent-identity');
  const source = task?.source === 'cli' ? 'CLI' : task?.source === 'desktop' ? 'Desktop' : task?.source;
  identity.append(element('span', 'agent-dot'), element('span', 'agent-label', AGENTS[pet.agentId].name));
  if (source) identity.append(element('span', 'source-tag', source));

  const right = element('div', 'header-right');
  const dismiss = element('button', 'card-dismiss', '×');
  dismiss.type = 'button';
  dismiss.setAttribute('aria-label', '关闭');
  dismiss.addEventListener('click', () => {
    closePopover();
    if (view.pet.task?.state === 'grin') retireFinished(view);
  });
  right.append(element('span', `state-tag ${state}`, states[state]), dismiss);
  head.append(identity, right);
  card.append(head, element('div', 'task-title', task?.title ?? '当前没有任务'));
  if (task) {
    const meta = element('div', 'task-meta-row');
    meta.append(element('span', 'project-pill', `◈ ${task.projectName}`));
    if (showTimer) {
      const timer = element('span', 'think-timer', '⏱ ');
      timer.append(element('span', 'timer-value', timerText(task)));
      meta.append(timer);
    }
    card.append(meta);
    if (task.contextPct != null) card.append(contextRow(task.contextPct));
    const action = element('button', 'card-action');
    action.type = 'button';
    action.setAttribute('aria-label', `打开 ${task.title}`);
    action.addEventListener('click', () => { void focusTask(view); });
    card.append(action);
  } else {
    card.classList.add('idle-card');
  }
  return card;
}

function quoteBubble(view: PetView, quote: string) {
  const bubble = element('div', 'easter-bubble');
  const head = element('div', 'easter-head');
  head.append(element('span', '', `✦ ${AGENTS[view.pet.agentId].petName}`), element('span', '', '♪'));
  bubble.append(head, element('div', 'easter-text', quote), element('span', 'easter-tail'));
  return bubble;
}

function renderPopover() {
  if (!active || !snapshot) return;
  const view = pets.get(active.petId);
  if (!view || view.retiring || snapshot.suppressPets || drag?.moving) {
    closePopover();
    return;
  }
  const behavior = snapshot.config.behavior;
  const signature = JSON.stringify([active.stage, view.pet.task, behavior.showTimer, behavior.autoHideSec]);
  if (active.signature !== signature) {
    active.signature = signature;
    const card = active.stage === 'info'
      ? infoCard(view, behavior.showTimer)
      : quoteBubble(view, active.quote ?? '');
    const line = element('div', 'auto-close-line');
    card.append(line);
    popover.hidden = false;
    applyAccent(popover, view.pet.agentId);
    popover.replaceChildren(card);
    startCountdown(line, (behavior.autoHideSec ?? 0) * 1000);
  }
  placePopover();
  queueInputRegions();
}

async function focusTask(view: PetView) {
  const task = view.pet.task;
  if (!task || focusPending) return;
  focusPending = true;
  try {
    const result = await invoke<{ focused: boolean; message: string }>('focus_task', { taskId: task.taskId });
    if (!result.focused) {
      feedbackMessage(result.message);
      return;
    }
    if (active?.petId === view.pet.id) closePopover();
    if (view.pet.task?.state === 'grin') retireFinished(view);
  } catch (error) {
    feedbackMessage(String(error));
  } finally {
    focusPending = false;
  }
}

function retireFinished(view: PetView) {
  const task = view.pet.task;
  if (!task || view.retiring) return;
  view.retiring = true;
  view.element.classList.add('retiring');
  queueInputRegions();
  window.setTimeout(() => {
    void invoke('dismiss_task', { taskId: task.taskId }).catch((error) => {
      view.retiring = false;
      view.element.classList.remove('retiring');
      queueInputRegions();
      feedbackMessage(String(error));
    });
  }, matchMedia('(prefers-reduced-motion: reduce)').matches ? 0 : 280);
}

function applySnapshot(updated: AppSnapshot) {
  const previous = snapshot;
  snapshot = updated;
  const { config } = updated;
  document.documentElement.dataset.theme = config.dock.theme;
  dock.dataset.mirror = String(config.dock.mirrorLeft);
  dock.style.opacity = String(config.dock.opacity / 100);
  dock.hidden = updated.suppressPets;
  const visible = new Set(updated.pets.map((pet) => pet.id));
  for (const [id, view] of pets) {
    if (visible.has(id)) continue;
    clearTimeout(view.pokeTimeout);
    view.element.remove();
    pets.delete(id);
    if (active?.petId === id) closePopover();
  }

  for (const [index, pet] of updated.pets.entries()) {
    let view = pets.get(pet.id);
    if (!view) {
      view = createPet(pet);
      pets.set(pet.id, view);
    }
    const next = dock.children.item(index);
    if (next !== view.element) dock.insertBefore(view.element, next);
    const skin = updated.skins.find(({ id, agentId }) => id === pet.skinId && agentId === pet.agentId);
    paintPet(view, pet, skin);
  }
  placeDock();

  if (previous && !updated.suppressPets && !config.behavior.doNotDisturb && !drag?.moving) {
    const previousStates = new Map(previous.tasks.map((task) => [task.taskId, task.state]));
    const notification = updated.pets.filter((pet) => {
      const task = pet.task;
      if (!task || previousStates.get(task.taskId) === task.state) return false;
      return (task.state === 'grin' && config.behavior.notifyComplete)
        || (task.state === 'wait' && config.behavior.notifyWait);
    }).sort((a, b) => b.task!.updatedAt - a.task!.updatedAt)[0];
    if (notification) {
      const view = pets.get(notification.id);
      if (view) openPopover(view, 'info');
      playChime(notification.task?.state === 'wait' ? 390 : 760);
    }
  }

  renderPopover();
  queueInputRegions();
}

popover.addEventListener('mouseenter', () => countdown?.pause());
popover.addEventListener('mouseleave', () => countdown?.play());
popover.addEventListener('contextmenu', (event) => event.preventDefault());
window.addEventListener('resize', () => {
  placeDock();
  placePopover();
  queueInputRegions();
});
window.addEventListener('keydown', (event) => {
  if (event.key === 'Escape') closePopover();
});
window.setInterval(() => {
  if (!active || active.stage !== 'info') return;
  const task = pets.get(active.petId)?.pet.task;
  const timer = popover.querySelector<HTMLElement>('.timer-value');
  if (task?.state === 'work' && timer) timer.textContent = timerText(task);
}, 250);

async function start() {
  let sawEvent = false;
  await listenSnapshots((updated) => {
    sawEvent = true;
    applySnapshot(updated);
  });
  const initial = await getSnapshot();
  if (!sawEvent) applySnapshot(initial);
}

queueInputRegions();
void start().catch((error) => {
  console.error(error);
  feedbackMessage(String(error));
});
