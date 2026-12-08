import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const rootDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const assetsDir = path.join(rootDir, 'assets');
const targetDir = path.join(rootDir, 'src-tauri', 'resources', 'skins');
const keepFile = path.join(targetDir, '.gitkeep');

const AGENT_DIRS = [
  'Gemini',
  'antigravity',
  'ChatGPT',
  'codex',
  'Claude',
  'claude',
  'DeepSeek',
  'deepseek',
];

const WHITELIST_FILES = new Set([
  'idle.webp',
  'work.webp',
  'eat.webp',
  'wait.webp',
  'xd.webp',
  'grin.webp',
  'skin.json',
]);

const EXCLUDED_SKIN_DIRS = new Set(['test', 'rainbow']);
const DEFAULT_AGENTS = ['Gemini', 'ChatGPT', 'Claude', 'DeepSeek'];
const DEFAULT_FRAMES = ['idle.webp', 'work.webp', 'wait.webp', 'xd.webp', 'grin.webp'];

function cleanTarget() {
  fs.mkdirSync(targetDir, { recursive: true });
  for (const entry of fs.readdirSync(targetDir, { withFileTypes: true })) {
    if (entry.name === '.gitkeep') continue;
    fs.rmSync(path.join(targetDir, entry.name), { recursive: true, force: true });
  }
  if (!fs.existsSync(keepFile)) {
    fs.writeFileSync(keepFile, '');
  }
}

function isValidSkinDir(skinPath, name) {
  if (!name || name.startsWith('.')) return false;
  if (EXCLUDED_SKIN_DIRS.has(name.toLowerCase())) return false;
  const idlePath = path.join(skinPath, 'idle.webp');
  return fs.existsSync(idlePath) && fs.statSync(idlePath).isFile();
}

function stageDefaults() {
  for (const agent of DEFAULT_AGENTS) {
    for (const frame of DEFAULT_FRAMES) {
      const source = path.join(assetsDir, agent, 'default', frame);
      if (!fs.lstatSync(source, { throwIfNoEntry: false })?.isFile()) {
        throw new Error(`Missing release skin frame: ${path.relative(rootDir, source)}`);
      }
    }
  }
  for (const agent of DEFAULT_AGENTS) {
    const target = path.join(targetDir, agent, 'default');
    fs.mkdirSync(target, { recursive: true });
    for (const frame of DEFAULT_FRAMES) {
      fs.copyFileSync(path.join(assetsDir, agent, 'default', frame), path.join(target, frame));
    }
  }
  console.log(`[stage-skins] staged ${DEFAULT_AGENTS.length} default skins (${DEFAULT_AGENTS.length * DEFAULT_FRAMES.length} WebP frames)`);
}

function stageSkins() {
  cleanTarget();
  if (process.argv.includes('--clean')) {
    console.log('[stage-skins] cleaned resources/skins/ (kept .gitkeep)');
    return;
  }
  if (!process.argv.includes('--all')) {
    if (process.argv.includes('--allow-missing') && !fs.existsSync(assetsDir)) {
      console.log('[stage-skins] assets/ not found; building without bundled skins');
      return;
    }
    stageDefaults();
    return;
  }
  if (!fs.existsSync(assetsDir) || !fs.statSync(assetsDir).isDirectory()) {
    console.log('[stage-skins] assets/ not found; kept empty resources/skins/');
    return;
  }

  let skinCount = 0;
  let fileCount = 0;

  for (const agentDirName of AGENT_DIRS) {
    const agentSourceDir = path.join(assetsDir, agentDirName);
    if (!fs.existsSync(agentSourceDir) || !fs.statSync(agentSourceDir).isDirectory()) {
      continue;
    }

    for (const entry of fs.readdirSync(agentSourceDir, { withFileTypes: true })) {
      if (!entry.isDirectory()) continue;
      const skinSourceDir = path.join(agentSourceDir, entry.name);
      if (!isValidSkinDir(skinSourceDir, entry.name)) continue;

      const skinTargetDir = path.join(targetDir, agentDirName, entry.name);
      fs.mkdirSync(skinTargetDir, { recursive: true });
      skinCount += 1;

      for (const fileEntry of fs.readdirSync(skinSourceDir, { withFileTypes: true })) {
        if (!fileEntry.isFile() || !WHITELIST_FILES.has(fileEntry.name)) continue;
        fs.copyFileSync(
          path.join(skinSourceDir, fileEntry.name),
          path.join(skinTargetDir, fileEntry.name),
        );
        fileCount += 1;
      }
    }
  }

  console.log(`[stage-skins] staged ${skinCount} skin(s), ${fileCount} file(s) -> src-tauri/resources/skins/`);
}

stageSkins();
