import { invoke } from '@tauri-apps/api/core';
import {
  AGENTS, describeQuota, durationSec, formatDuration, getSnapshot, listenSnapshots, skinUrl,
  type AgentId, type AppSnapshot, type Edge, type Frame, type Pet, type QuotaWindow, type Skin, type Task,
} from './shared';
import { createPetFrameLoader } from './pet-frames';
import { completionStart, PetMotion } from './pet-motion';
import { createPetClock, createPetRenderer, type SpriteRoom } from './pet-renderer';
import '../design/tokens.css';
import './overlay.css';

type Region = { x: number; y: number; width: number; height: number };
type RegionPayload = { regions: Region[]; viewportWidth: number; viewportHeight: number };
type DockPosition = { edge: Edge; position: number };
type Popover = {
  petId: string;
  stage: 'info' | 'quote';
  quote?: string;
  signature?: string;
  quotaSignature?: string;
  completion?: Task;
  waiting?: Task;
};
type PetView = {
  element: HTMLDivElement;
  button: HTMLButtonElement;
  badge: HTMLSpanElement;
  overflow: HTMLSpanElement;
  pet: Pet;
  skinKey?: string;
  frames: Map<Frame, HTMLImageElement>;
  motion: PetMotion;
  draw: ReturnType<typeof createPetRenderer>;
  room?: SpriteRoom;
  retiring?: boolean;
};
type Drag = {
  pointerId: number;
  view: PetView;
  startX: number;
  startY: number;
  startLeft: number;
  startTop: number;
  mode?: 'reorder' | 'group';
  layout?: {
    vertical: boolean;
    bounds: DOMRect;
    size: number;
    step: number;
    slots: PetView[];
    origin: number;
  };
  target?: PetView;
};

const dock = document.querySelector<HTMLDivElement>('#mopet-dock')!;
const popover = document.querySelector<HTMLDivElement>('#pet-popover')!;
const feedback = document.querySelector<HTMLOutputElement>('#focus-feedback')!;
const pets = new Map<string, PetView>();
const loadPetFrames = createPetFrameLoader();
const quoteIndex = new Map<AgentId, number>();
const states = { idle: '待机', work: '思考中', wait: '待确认', grin: '已完成' };
const reduceMotion = matchMedia('(prefers-reduced-motion: reduce)');
const COMPLETION_CLOSE_MS = 8000;
let celebrations = new Map<string, number>();
let petSize = 0;
let snapshot: AppSnapshot | undefined;
let active: Popover | undefined;
const acknowledgedWaits = new Map<string, Task>();
let countdown: Animation | undefined;
let pendingPosition: DockPosition | undefined;
let drag: Drag | undefined;
let pendingOrder: Drag | undefined;
let focusPending = false;
let feedbackTimer: number | undefined;
let audio: AudioContext | undefined;
let regionFrame = 0;
let pendingRegions: RegionPayload | undefined;
let inputUpdateRunning = false;
let previousRegions = '';

const refreshPetMotion = createPetClock(
  () => Boolean(snapshot && !snapshot.suppressPets && !document.hidden && pets.size && petSize > 0),
  (now) => {
    const breathe = snapshot!.config.dock.breathe;
    const mirrored = dock.dataset.edge === 'left' && snapshot!.config.dock.mirrorLeft;
    let moving = false;
    let nextChange = Infinity;
    for (const view of pets.values()) {
      const sample = view.motion.sample(now, breathe, reduceMotion.matches);
      view.draw(view.frames, sample.frame, sample.pose, petSize, mirrored, drag?.mode ? undefined : view.room);
      moving ||= sample.moving;
      nextChange = Math.min(nextChange, sample.nextChange);
    }
    return { moving, nextChange };
  },
);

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
  if (!snapshot || drag?.mode) {
    refreshPetMotion();
    return;
  }
  const { size, gap } = snapshot.config.dock;
  const { edge, position } = pendingPosition ?? snapshot.config.dock;
  dock.dataset.edge = edge;
  const vertical = isVertical(edge);
  const count = Math.max(1, dock.childElementCount);
  const space = vertical ? innerHeight : innerWidth;
  const fittedGap = Math.min(gap, space / (count * 4));
  const fittedSize = Math.min(size, (space - fittedGap * (count - 1)) / count);
  petSize = fittedSize;
  dock.style.setProperty('--pet-size', `${fittedSize}px`);
  dock.style.setProperty('--mp-pet-gap', `${fittedGap}px`);
  const length = count * fittedSize + (count - 1) * fittedGap;
  const width = innerWidth - (vertical ? fittedSize : length);
  const height = innerHeight - (vertical ? length : fittedSize);
  const x = vertical ? (edge === 'left' ? 0 : width) : width * position;
  const y = vertical ? height * position : (edge === 'top' ? 0 : height);
  dock.style.left = `${x}px`;
  dock.style.top = `${y}px`;
  for (const [index, pet] of snapshot.pets.entries()) {
    const view = pets.get(pet.id)!;
    const offset = index * (fittedSize + fittedGap);
    const left = x + (vertical ? 0 : offset);
    const top = y + (vertical ? offset : 0);
    const room: SpriteRoom = [top, innerWidth - left - fittedSize, innerHeight - top - fittedSize, left];
    if (!view.room?.every((value, index) => value === room[index])) view.room = room;
  }
  refreshPetMotion();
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
    placePopover();
    let regions: Region[];
    if (drag?.mode) {
      regions = [{ x: 0, y: 0, width: innerWidth, height: innerHeight }];
    } else {
      const targets: HTMLElement[] = [...pets.values()]
        .filter((view) => !view.retiring && !dock.hidden).map(({ button }) => button);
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
  const slot = element('div', 'pet-slot');
  applyAccent(slot, pet.agentId);
  const button = element('button', 'pet-button');
  button.type = 'button';
  const figure = element('span', 'pet-figure');
  const touch = element('span', 'pet-touch');
  const sprite = element('span', 'pet-sprite-wrap');
  const canvas = element('canvas', 'pet-canvas');
  const fallback = element('span', 'pet-fallback');
  sprite.setAttribute('aria-hidden', 'true');
  canvas.hidden = true;
  const badge = element('span', 'clone-badge');
  const overflow = element('span', 'clone-badge overflow-badge');
  sprite.append(canvas, fallback);
  touch.append(sprite);
  figure.append(touch);
  button.append(figure);
  slot.append(element('span', 'pet-aura'), badge, overflow, button);
  if (pet.id !== `slot-${pet.agentId}-0`) {
    slot.classList.add('entering');
    figure.addEventListener('animationend', (event) => {
      if (event.target === figure) slot.classList.remove('entering');
    });
  }

  const view: PetView = {
    element: slot, button, badge, overflow, pet, frames: new Map(),
    motion: new PetMotion(), draw: createPetRenderer(canvas, fallback),
  };
  button.addEventListener('pointerdown', (event) => beginDrag(view, event));
  button.addEventListener('pointermove', moveDrag);
  button.addEventListener('pointerup', (event) => endDrag(event, true));
  button.addEventListener('pointercancel', (event) => endDrag(event, false));
  button.addEventListener('lostpointercapture', (event) => endDrag(event, false));
  button.addEventListener('click', (event) => { if (event.detail === 0) poke(view); });
  button.addEventListener('contextmenu', (event) => {
    event.preventDefault();
    closePopover();
    void invoke('open_console').catch((error) => feedbackMessage(String(error)));
  });
  return view;
}

function setSkin(view: PetView, skin: Skin | undefined) {
  const key = skin ? JSON.stringify(skin.frames) : '';
  if (view.skinKey === key) return;
  view.skinKey = key;
  if (!skin) {
    view.frames = new Map();
    return;
  }
  const urls = {
    idle: skinUrl(skin, 'idle')!, work: skinUrl(skin, 'work')!, wait: skinUrl(skin, 'wait')!,
    xd: skinUrl(skin, 'xd')!, grin: skinUrl(skin, 'grin')!,
  };
  // Keep the current image visible until the new skin is ready to swap as a unit.
  void loadPetFrames(urls).then((frames) => {
    if (view.skinKey !== key || pets.get(view.pet.id) !== view) return;
    view.frames = frames;
    refreshPetMotion();
  });
}

function sameRound(first: Task | null | undefined, second: Task | null | undefined) {
  return first?.taskId === second?.taskId && first?.startedAt === second?.startedAt;
}

function paintPet(view: PetView, pet: Pet, skin: Skin | undefined, now: number) {
  if (view.retiring && !sameRound(view.pet.task, pet.task)) {
    view.retiring = false;
    view.element.classList.remove('retiring');
  }
  view.pet = pet;
  const state = pet.task?.state ?? 'idle';
  view.element.dataset.state = state;
  view.button.setAttribute('aria-label', `${AGENTS[pet.agentId].petName} · ${states[state]}`);
  view.badge.hidden = pet.badge == null;
  view.badge.textContent = pet.badge == null ? '' : `#${pet.badge}`;
  view.overflow.hidden = !pet.overflowCount;
  view.overflow.textContent = pet.overflowCount ? `+${pet.overflowCount}` : '';
  view.motion.setPosture(state, now, pet.task ? celebrations.get(pet.task.taskId) : undefined);
  setSkin(view, skin);
}

function beginDrag(view: PetView, event: PointerEvent) {
  if (event.button !== 0 || drag || pendingOrder || view.retiring) return;
  drag = {
    pointerId: event.pointerId, view, startX: event.clientX, startY: event.clientY,
    startLeft: parseFloat(dock.style.left), startTop: parseFloat(dock.style.top),
  };
  view.button.setPointerCapture(event.pointerId);
  view.motion.press(performance.now());
  refreshPetMotion();
}

function cancelPress(view: PetView) {
  view.motion.cancelTouch();
  refreshPetMotion();
}

function clearOrderPreview(gesture: Drag) {
  gesture.view.element.classList.remove('reorder-picked');
  for (const slot of gesture.layout?.slots ?? []) slot.element.style.removeProperty('transform');
  gesture.target = undefined;
}

function reorderAction(from: Pet, to: Pet) {
  if (from.id === to.id) return;
  const fromClone = from.id.startsWith('clone-');
  const toClone = to.id.startsWith('clone-');
  if (!fromClone && !toClone) {
    return { command: 'swap_agents', from: from.agentId, to: to.agentId };
  }
  if ((fromClone && toClone) || from.agentId === to.agentId) {
    if (from.task && to.task) {
      return { command: 'swap_tasks', from: from.task.taskId, to: to.task.taskId };
    }
  }
}

function previewOrder(gesture: Drag, offset: number) {
  const layout = gesture.layout!;
  const { slots, vertical, origin, step } = layout;
  const from = slots.indexOf(gesture.view);
  // Change slots only after crossing a neighbour's centre.
  const to = clamp(from + Math.trunc(offset / step), 0, slots.length - 1);
  const target = slots[to];
  gesture.target = reorderAction(gesture.view.pet, target.pet) ? target : undefined;
  const ordered = [...slots];
  if (gesture.target) [ordered[from], ordered[to]] = [ordered[to], ordered[from]];
  gesture.view.element.classList.add('reorder-picked');
  for (const [index, slot] of slots.entries()) {
    const delta = slot === gesture.view
      ? clamp(origin + index * step + offset, 0, (vertical ? innerHeight : innerWidth) - layout.size) - (origin + index * step)
      : (ordered.indexOf(slot) - index) * step;
    slot.element.style.transform = vertical
      ? `translate3d(0, ${delta}px, 0)`
      : `translate3d(${delta}px, 0, 0)`;
  }
}

function moveDrag(event: PointerEvent) {
  if (!drag || event.pointerId !== drag.pointerId) return;
  const dx = event.clientX - drag.startX;
  const dy = event.clientY - drag.startY;
  if (!drag.mode) {
    if (Math.hypot(dx, dy) <= 6) return;
    cancelPress(drag.view);
    dock.classList.add('dragging');
    closePopover();
    const vertical = dock.dataset.edge === 'left' || dock.dataset.edge === 'right';
    const bounds = dock.getBoundingClientRect();
    const slots = [...pets.values()].filter((view) => !view.retiring)
      .sort((a, b) => a.element.compareDocumentPosition(b.element) & Node.DOCUMENT_POSITION_FOLLOWING ? -1 : 1);
    const size = drag.view.button.offsetWidth;
    const length = vertical ? bounds.height : bounds.width;
    drag.layout = { vertical, bounds, size, slots, step: (length - size) / Math.max(1, slots.length - 1),
      origin: vertical ? bounds.top : bounds.left };
    drag.mode = snapshot?.config.dock.dragReorder && slots.length > 1 && slots.length === dock.childElementCount
      ? 'reorder' : 'group';
  }
  const { vertical, bounds, size } = drag.layout!;
  if (drag.mode === 'reorder') {
    const along = vertical ? event.clientY : event.clientX;
    const [min, max] = vertical ? [bounds.top, bounds.bottom] : [bounds.left, bounds.right];
    if (Math.abs(vertical ? dx : dy) <= 0.65 * size && along >= min - 36 && along <= max + 36) {
      previewOrder(drag, vertical ? dy : dx);
      queueInputRegions();
      return;
    }
    clearOrderPreview(drag);
    drag.mode = 'group';
  }
  dock.style.left = `${clamp(drag.startLeft + dx, 0, innerWidth - bounds.width)}px`;
  dock.style.top = `${clamp(drag.startTop + dy, 0, innerHeight - bounds.height)}px`;
  queueInputRegions();
}

function endDrag(event: PointerEvent, snap: boolean) {
  if (!drag || event.pointerId !== drag.pointerId) return;
  const ended = drag;
  drag = undefined;
  dock.classList.remove('dragging');
  const { view } = ended;
  if (view.button.hasPointerCapture(event.pointerId)) view.button.releasePointerCapture(event.pointerId);
  if (!ended.mode) {
    if (snap && !view.retiring) poke(view);
    else cancelPress(view);
    return;
  }
  if (ended.mode === 'reorder') {
    const action = snap && ended.target && reorderAction(view.pet, ended.target.pet);
    if (action) {
      const { command, from, to } = action;
      pendingOrder = ended;
      void invoke(command, { from, to })
        .catch((error) => feedbackMessage(String(error)))
        .finally(() => {
          if (pendingOrder !== ended) return;
          pendingOrder = undefined;
          clearOrderPreview(ended);
          queueInputRegions();
        });
      queueInputRegions();
      return;
    }
    clearOrderPreview(ended);
    queueInputRegions();
    return;
  }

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
  view.motion.release(performance.now());
  refreshPetMotion();

  if (!reduceMotion.matches) {
    for (const [index, mark] of ['✦', '♥', '♪', '✧'].entries()) {
      const particle = element('span', 'particle', mark);
      particle.style.setProperty('--tx', `${(index - 1.5) * 18}px`);
      particle.style.setProperty('--ty', `${-29 - (index % 3) * 7}px`);
      particle.style.color = 'var(--agent-color)';
      particle.addEventListener('animationend', () => particle.remove(), { once: true });
      view.element.append(particle);
    }
  }

  acknowledgeWait();
  if (active?.petId !== view.pet.id) {
    openPopover(view, 'info');
  } else if (active.stage === 'info') {
    openPopover(view, 'quote');
  } else {
    closePopover();
  }
}

function acknowledgeWait() {
  const waiting = active?.waiting;
  if (waiting) acknowledgedWaits.set(waiting.taskId, waiting);
}

function dismissPopover() {
  acknowledgeWait();
  closePopover();
  showWaitingNotice();
}

function closePopover() {
  active = undefined;
  countdown?.cancel();
  countdown = undefined;
  popover.hidden = true;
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
  renderPopover();
}

function startCountdown(line: HTMLDivElement, milliseconds: number, elapsed?: number) {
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
  if (elapsed !== undefined) animation.currentTime = Math.min(elapsed, milliseconds);
  else if (popover.matches(':hover')) animation.pause();
  animation.onfinish = () => {
    if (countdown === animation) closePopover();
  };
}

function timerText(task: Task) {
  const time = formatDuration(durationSec(task));
  return task.state === 'grin' ? `耗时 ${time}` : time;
}

function metricRow(label: string, percentage: number, remaining = false) {
  const pct = clamp(Math.round(percentage), 0, 100);
  const bar = element('div', 'hbar-row');
  const summary = element('span', 'hbar-label', label);
  const track = element('div', 'hbar-track');
  const pressure = remaining ? 100 - pct : pct;
  const fill = element('div', pressure >= 90 ? 'hbar-fill high' : pressure >= 75 ? 'hbar-fill warn' : 'hbar-fill');
  track.setAttribute('aria-hidden', 'true');
  fill.style.width = `${pct}%`;
  track.append(fill);
  bar.append(summary, track, element('span', 'hbar-val', `${pct}%`));
  return bar;
}

function infoCard(view: PetView, showTimer: boolean, quotas: [string, QuotaWindow][] = [], quotaNote?: string) {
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
    dismissPopover();
    if (task?.state === 'grin') retireFinished(view, task);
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
  }
  card.append(jumpButton(view, state === 'grin' ? '查看任务并关闭完成提示' : `打开 ${task?.title ?? AGENTS[pet.agentId].name}`));
  updateCardMetrics(card, task?.contextPct ?? null, quotas, quotaNote);
  return card;
}

function updateCardMetrics(card: HTMLElement, context: number | null, quotas: [string, QuotaWindow][], quotaNote?: string) {
  card.querySelector('.metrics-strips')?.remove();
  if (quotas.length || context !== null) {
    const metrics = element('div', 'metrics-strips');
    for (const [label, window] of quotas) metrics.append(metricRow(`${label}额度`, window.remainingPct, true));
    if (context !== null) metrics.append(metricRow('上下文', context));
    card.insertBefore(metrics, card.querySelector('.card-action'));
  }
  if (quotas.length) {
    const descriptions = quotas.map(([label, quota]) => describeQuota(label, quota));
    if (quotaNote) descriptions.push(quotaNote);
    card.title = descriptions.join(' · ');
  } else card.removeAttribute('title');
}

function jumpButton(view: PetView, label: string) {
  const action = element('button', 'card-action');
  action.type = 'button';
  action.setAttribute('aria-label', label);
  action.addEventListener('click', () => { void focusPet(view); });
  return action;
}

function quoteBubble(view: PetView, quote: string) {
  const bubble = element('div', 'easter-bubble');
  const head = element('div', 'easter-head');
  head.append(element('span', '', `✦ ${AGENTS[view.pet.agentId].petName}`), element('span', '', '♪'));
  const label = view.pet.task?.title ?? AGENTS[view.pet.agentId].name;
  bubble.append(head, element('div', 'easter-text', quote), element('span', 'easter-tail'), jumpButton(view, `打开 ${label}`));
  return bubble;
}

function renderPopover() {
  if (!active || !snapshot) return;
  const view = pets.get(active.petId);
  if (!view || view.retiring || snapshot.suppressPets || drag?.mode) {
    closePopover();
    return;
  }
  const behavior = snapshot.config.behavior;
  const quotaConfig = snapshot.config.quota;
  const quota = snapshot.quotas[view.pet.agentId];
  const quotas: [string, QuotaWindow][] = [];
  if (active.stage === 'info' && quotaConfig.enabled) {
    if (quotaConfig.showFiveHour && quota?.fiveHour) quotas.push(['5h', quota.fiveHour]);
    if (quotaConfig.showWeekly && quota?.weekly) quotas.push(['周', quota.weekly]);
  }
  const task = active.stage === 'info' ? view.pet.task : null;
  if (active.completion && (task?.state !== 'grin' || !sameRound(task, active.completion))) {
    closePopover();
    return;
  }
  if (active.waiting && (task?.state !== 'wait' || !sameRound(task, active.waiting))) {
    closePopover();
    return;
  }
  active.completion = task?.state === 'grin' ? task : undefined;
  active.waiting = task?.state === 'wait' ? task : undefined;
  const deadline = active.completion ? view.pet.completionDeadline : null;
  const signature = JSON.stringify([active.stage, view.pet.task, deadline, behavior.showTimer, behavior.autoHideSec]);
  const quotaNote = quotas.length ? quota?.note ?? undefined : undefined;
  const quotaSignature = JSON.stringify([quotas, quotaNote]);
  if (active.signature !== signature) {
    active.signature = signature;
    const card = active.stage === 'info'
      ? infoCard(view, behavior.showTimer, quotas, quotaNote)
      : quoteBubble(view, active.quote ?? '');
    const line = element('div', 'auto-close-line');
    line.setAttribute('aria-hidden', 'true');
    card.append(line);
    popover.hidden = false;
    applyAccent(popover, view.pet.agentId);
    popover.replaceChildren(card);
    if (active.waiting) startCountdown(line, 0);
    else if (deadline != null) startCountdown(line, COMPLETION_CLOSE_MS, Math.max(0, Date.now() + COMPLETION_CLOSE_MS - deadline));
    else startCountdown(line, (behavior.autoHideSec ?? 0) * 1000);
  } else if (quotaSignature !== active.quotaSignature) {
    const card = popover.querySelector<HTMLElement>('.info-card');
    if (card) updateCardMetrics(card, task?.contextPct ?? null, quotas, quotaNote);
  }
  active.quotaSignature = quotaSignature;
  queueInputRegions();
}

async function focusPet(view: PetView) {
  const task = view.pet.task;
  const completed = task?.state === 'grin' ? task : null;
  const opening = active;
  if (completed) closePopover();
  if (focusPending) {
    if (completed) retireFinished(view, completed);
    return;
  }
  focusPending = true;
  try {
    const result = await invoke<{ focused: boolean; launched: boolean; message: string }>(
      task ? 'focus_task' : 'focus_agent', task ? { taskId: task.taskId } : { agentId: view.pet.agentId },
    );
    if (!completed && (result.focused || result.launched) && active === opening) {
      dismissPopover();
    }
    if (!result.focused) feedbackMessage(result.message);
  } catch (error) {
    feedbackMessage(String(error));
  } finally {
    focusPending = false;
    if (completed) retireFinished(view, completed);
  }
}

function showWaitingNotice() {
  if (active?.waiting) return true;
  if (!snapshot || snapshot.suppressPets || drag?.mode) return false;
  const { notifyWait, doNotDisturb } = snapshot.config.behavior;
  if (!notifyWait || doNotDisturb) return false;
  const next = snapshot.pets.find(({ task }) => task?.state === 'wait'
    && !sameRound(acknowledgedWaits.get(task.taskId), task));
  const view = next && pets.get(next.id);
  if (!view || view.retiring) return false;
  openPopover(view, 'info');
  playChime(390);
  return true;
}

function retireFinished(view: PetView, task: Task) {
  if (view.retiring || view.pet.task?.state !== 'grin' || !sameRound(view.pet.task, task)) return;
  view.retiring = true;
  view.element.classList.add('retiring');
  queueInputRegions();
  window.setTimeout(() => {
    void invoke('dismiss_task', { taskId: task.taskId, startedAt: task.startedAt }).catch((error) => {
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
  const slotsChanged = updated.pets.some((pet, index) =>
    pet.id !== previous?.pets[index]?.id || pet.task?.taskId !== previous?.pets[index]?.task?.taskId)
    || updated.pets.length !== previous?.pets.length;
  if (pendingOrder && slotsChanged) {
    clearOrderPreview(pendingOrder);
    pendingOrder = undefined;
  }
  if (drag && (updated.suppressPets || slotsChanged || updated.config.dock.edge !== previous?.config.dock.edge
      || updated.config.dock.dragReorder !== previous?.config.dock.dragReorder)) {
    const interrupted = drag;
    drag = undefined;
    dock.classList.remove('dragging');
    clearOrderPreview(interrupted);
    cancelPress(interrupted.view);
    if (interrupted.view.button.hasPointerCapture(interrupted.pointerId)) {
      interrupted.view.button.releasePointerCapture(interrupted.pointerId);
    }
  }
  const { config } = updated;
  const now = performance.now();
  const wallNow = Date.now();
  const previousTasks = new Map(previous?.tasks.map((task) => [task.taskId, task]));
  const waitingIds = new Set(updated.tasks.filter((task) => task.state === 'wait'
    && sameRound(acknowledgedWaits.get(task.taskId), task)).map((task) => task.taskId));
  for (const key of acknowledgedWaits.keys()) {
    if (!waitingIds.has(key)) acknowledgedWaits.delete(key);
  }
  const nextCelebrations = new Map<string, number>();
  for (const task of updated.tasks) {
    const start = completionStart(task, previousTasks.get(task.taskId), celebrations.get(task.taskId), now, wallNow);
    if (start !== undefined) nextCelebrations.set(task.taskId, start);
  }
  celebrations = nextCelebrations;
  document.documentElement.dataset.theme = config.dock.theme;
  dock.style.opacity = String(config.dock.opacity / 100);
  dock.hidden = updated.suppressPets;
  const visible = new Set(updated.pets.map((pet) => pet.id));
  for (const [id, view] of pets) {
    if (visible.has(id)) continue;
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
    paintPet(view, pet, skin, now);
  }
  placeDock();

  renderPopover();
  if (!showWaitingNotice() && previous && !updated.suppressPets && !config.behavior.doNotDisturb && !drag?.mode) {
    const notification = updated.pets.filter((pet) => {
      const task = pet.task;
      if (!task) return false;
      const previous = previousTasks.get(task.taskId);
      if (previous?.state === task.state && sameRound(previous, task)) return false;
      return task.state === 'grin' && config.behavior.notifyComplete;
    }).sort((a, b) => b.task!.updatedAt - a.task!.updatedAt)[0];
    if (notification) {
      const view = pets.get(notification.id);
      if (view) openPopover(view, 'info');
      playChime(760);
    }
  }

  queueInputRegions();
}

popover.addEventListener('mouseenter', () => {
  if (!active?.completion) countdown?.pause();
});
popover.addEventListener('mouseleave', () => {
  if (!active?.completion) countdown?.play();
});
popover.addEventListener('contextmenu', (event) => event.preventDefault());
window.addEventListener('resize', () => {
  placeDock();
  queueInputRegions();
});
document.addEventListener('visibilitychange', refreshPetMotion);
reduceMotion.addEventListener('change', refreshPetMotion);
window.addEventListener('keydown', (event) => {
  if (event.key === 'Escape') dismissPopover();
});
window.setInterval(() => {
  if (!active || active.stage !== 'info') return;
  const task = pets.get(active.petId)?.pet.task;
  const timer = popover.querySelector<HTMLElement>('.timer-value');
  if (task?.state === 'work' && timer) {
    const time = timerText(task);
    if (timer.textContent !== time) timer.textContent = time;
  }
}, 250);

async function warmPopoverFonts() {
  const root = element('div', 'overlay-font-warmup');
  root.setAttribute('aria-hidden', 'true');
  root.inert = true;
  const now = Date.now();
  const view = createPet({
    id: 'slot-antigravity-0', agentId: 'antigravity', skinId: null, completionDeadline: null,
    badge: null, overflowCount: 0,
    task: {
      taskId: 'preview', agentId: 'antigravity', source: 'desktop', state: 'work',
      title: '验证 X11 窗口聚焦与多任务分身', projectName: 'MoPet',
      startedAt: now, updatedAt: now, durationSec: 0, contextPct: 32, windowHint: null,
    },
  });
  applyAccent(root, view.pet.agentId);
  const card = infoCard(view, true);
  const bubble = quoteBubble(view, '星光校准完毕，摸摸头，继续一起工作吧 ✦');
  const samples = [
    element('div', 'state-tag', '待机思考中待确认已完成 ×'),
    element('div', 'task-title', '验证窗口聚焦与多任务分身当前没有任务'),
    element('div', 'easter-text', '星光校准完毕，摸摸头，继续一起工作吧'),
    element('div', 'think-timer', '⏱ 00:00 0123456789%'),
    element('div', 'particle', '✦ ♥ ♪ ✧'),
    element('div', 'hbar-label', '◈ 上下文 Antigravity Codex CLI Desktop'),
  ];
  root.append(card, bubble, ...samples);
  document.body.append(root);
  // Warm the actual card styles and glyphs before the transparent dock is ready.
  const canvas = document.createElement('canvas');
  canvas.width = 640;
  canvas.height = 20;
  const context = canvas.getContext('2d');
  if (context) {
    for (const sample of samples) {
      const style = getComputedStyle(sample);
      context.font = `${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
      context.fillText(sample.textContent ?? '', 0, 16);
    }
  }
  await new Promise<void>((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve())));
  root.remove();
}

async function start() {
  await warmPopoverFonts();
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
