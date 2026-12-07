import { convertFileSrc, invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';

export type AgentId = 'antigravity' | 'codex' | 'claude' | 'deepseek';
export type Edge = 'top' | 'right' | 'bottom' | 'left';
export type Theme = 'dark' | 'light';
export type TaskState = 'work' | 'wait' | 'grin';
export type Frame = 'idle' | 'xd' | TaskState;

export const AGENTS: Record<AgentId, { name: string; petName: string }> = {
  antigravity: { name: 'Antigravity', petName: 'Gemini 猫娘' },
  codex: { name: 'Codex', petName: 'GPT 小龙娘' },
  claude: { name: 'Claude Code', petName: 'Claude 大小姐' },
  deepseek: { name: 'DeepSeek', petName: 'DeepSeek 大肥鱼' },
};

export interface AgentConfig {
  enabled: boolean;
  skinId: string | null;
  quotes: string[];
  launchCommand: string;
  terminalMatch: string;
}

export interface DockConfig {
  edge: Edge;
  position: number;
  size: number;
  opacity: number;
  gap: number;
  theme: Theme;
  breathe: boolean;
  mirrorLeft: boolean;
  hideFullscreen: boolean;
  dragReorder: boolean;
}

export interface BehaviorConfig {
  showTimer: boolean;
  autoHideSec: number | null;
  notifyComplete: boolean;
  notifyWait: boolean;
  sound: boolean;
  doNotDisturb: boolean;
}

export interface Config {
  agents: Record<AgentId, AgentConfig>;
  agentOrder: AgentId[];
  dock: DockConfig;
  behavior: BehaviorConfig;
  maxPets: number;
  mockEnabled: boolean;
}

export interface Task {
  taskId: string;
  agentId: AgentId;
  source: string;
  state: TaskState;
  title: string;
  projectName: string;
  startedAt: number;
  durationSec: number;
  contextPct: number | null;
  windowHint: {
    pid: number | null;
    title: string | null;
    workspacePath: string | null;
    terminalMux: string | null;
  } | null;
  updatedAt: number;
}

export interface Skin {
  id: string;
  name: string;
  agentId: AgentId;
  frames: Record<Frame, string>;
}

export interface Pet {
  id: string;
  agentId: AgentId;
  task: Task | null;
  completionDeadline: number | null;
  skinId: string | null;
  badge: number | null;
  overflowCount: number;
}

export interface AppSnapshot {
  config: Config;
  skins: Skin[];
  pets: Pet[];
  tasks: Task[];
  suppressPets: boolean;
  autostart: boolean;
  adapters: {
    antigravity: SourceStatus;
    codex: SourceStatus;
    claude: SourceStatus;
    deepseek: SourceStatus;
    httpAddress: string | null;
  };
}

export interface SourceStatus {
  status: 'starting' | 'watching' | 'missing' | 'unavailable';
  active: number;
}

export function getSnapshot(): Promise<AppSnapshot> {
  return invoke('get_snapshot');
}

export function listenSnapshots(callback: (snapshot: AppSnapshot) => void): Promise<UnlistenFn> {
  return listen<AppSnapshot>('mopet:snapshot', ({ payload }) => callback(payload));
}

export function durationSec(task: Task): number {
  const activeSec = task.state === 'work' ? Math.max(0, Date.now() - task.updatedAt) / 1000 : 0;
  return task.durationSec + Math.floor(activeSec);
}

export function formatDuration(seconds: number): string {
  const minutes = Math.floor(seconds / 60);
  return [minutes, seconds % 60].map((unit) => String(unit).padStart(2, '0')).join(':');
}

export function skinUrl(skin: Skin | undefined, frame: Frame): string | undefined {
  const path = skin?.frames[frame];
  return path ? convertFileSrc(path) : undefined;
}
