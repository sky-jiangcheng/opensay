#!/usr/bin/env node
/**
 * CLI / 桌面 App 功能对齐检查。
 *
 * 不依赖任何第三方包，直接检查三个入口是否覆盖同一组能力：
 * - CLI 斜杠命令（cli/src/commands.rs）
 * - Tauri 命令与注册表（src-tauri）
 * - 前端 bridge 方法（frontend/src/bridge.ts）
 *
 * 任何一端新增/漏改都会在这里失败，避免两边功能悄悄漂移。
 */
import { readFileSync } from 'node:fs';

const root = new URL('..', import.meta.url);
const read = (path) => readFileSync(new URL(path, root), 'utf8');

const cliSrc = read('cli/src/commands.rs');
const tauriSrc = read('src-tauri/src/commands.rs');
const libSrc = read('src-tauri/src/lib.rs');
const bridgeSrc = read('frontend/src/bridge.ts');

const cliCommands = new Set(
  [...cliSrc.matchAll(/"(\/[a-z-]+)"/g)].map((match) => match[1]),
);
const helpBlock = cliSrc.match(/pub const HELP: &str = "([\s\S]*?)";/)?.[1] ?? '';
const helpCommands = new Set([...helpBlock.matchAll(/\/[a-z-]+/g)].map((match) => match[0]));

const tauriFns = new Set(
  [...tauriSrc.matchAll(/#\[tauri::command\][\s\S]*?pub\s+(?:async\s+)?fn\s+(\w+)/g)].map(
    (match) => match[1],
  ),
);
const handlerBlock = libSrc.match(/generate_handler!\[([\s\S]*?)\]/)?.[1] ?? '';
const registered = new Set(
  [...handlerBlock.matchAll(/commands::(\w+)/g)].map((match) => match[1]),
);

const apiBlock = bridgeSrc.match(/export const api = \{([\s\S]*?)\n\};/)?.[1] ?? '';
const bridgeMethods = new Set(
  [...apiBlock.matchAll(/^\s{2}(\w+):/gm)].map((match) => match[1]),
);
const bridgeCalls = new Set(
  [...bridgeSrc.matchAll(/call<[^>]*>\(\s*'([a-z_]+)'/g)].map((match) => match[1]),
);

/** 一份能力在三端的落点。CLI 为空表示该能力由练习流程自动触发或桌面专有。 */
const capabilities = [
  {
    label: '会话列表',
    tauri: ['list_sessions'],
    bridge: ['listSessions'],
    cli: ['/sessions'],
  },
  {
    label: '搜索 / 筛选 / 排序',
    tauri: ['list_sessions', 'search_sessions'],
    bridge: ['listSessions', 'searchSessions'],
    cli: ['/sessions', '/pick'],
  },
  {
    label: '置顶',
    tauri: ['set_session_pinned'],
    bridge: ['setSessionPinned'],
    cli: ['/pin', '/unpin'],
  },
  {
    label: '重命名',
    tauri: ['rename_session'],
    bridge: ['renameSession'],
    cli: ['/rename'],
  },
  {
    label: '删除',
    tauri: ['delete_session'],
    bridge: ['deleteSession'],
    cli: ['/delete'],
  },
  {
    label: '导出',
    tauri: ['export_session'],
    bridge: ['exportSession'],
    cli: ['/export'],
  },
  {
    label: '恢复 / 历史',
    tauri: ['restore_session', 'get_session', 'get_session_history'],
    bridge: ['restoreSession', 'getSession', 'sessionHistory'],
    cli: ['/restore'],
  },
  {
    label: '练习轨迹',
    tauri: ['get_session_history'],
    bridge: ['sessionHistory'],
    cli: ['/trail'],
  },
  {
    label: '错题本',
    tauri: ['list_mistakes'],
    bridge: ['listMistakes'],
    cli: ['/review'],
  },
  {
    label: '自由对话',
    tauri: ['chat_stream', 'record_message'],
    bridge: ['chat', 'recordMessage'],
    cli: ['/chat'],
  },
  {
    label: '评分 / 下一轮 / 回滚',
    tauri: ['submit_answer', 'next_turn', 'reset_practice', 'cancel_submit'],
    bridge: ['submit', 'nextTurn', 'reset', 'cancelSubmit'],
    cli: [],
    note: '练习流程自动触发',
  },
  {
    label: '配置',
    tauri: ['get_config', 'save_config', 'validate_config', 'configure_provider'],
    bridge: ['config', 'configure'],
    cli: ['/configure', '/config'],
  },
  {
    label: 'TTS（桌面专有）',
    tauri: ['tts_speak'],
    bridge: ['speak'],
    cli: [],
    note: '刻意不对齐',
  },
  {
    label: '语音识别（桌面专有）',
    tauri: ['asr_transcribe'],
    bridge: ['transcribe'],
    cli: [],
    note: '桌面专有',
  },
  {
    label: '局域网同步（桌面专有）',
    tauri: ['lan_start', 'lan_stop', 'lan_status'],
    bridge: ['lanStatus', 'lanStart', 'lanStop'],
    cli: [],
    note: '桌面专有',
  },
];

const failures = [];
const fail = (message) => failures.push(message);
const missingFrom = (set, names) => names.filter((name) => !set.has(name));

// 1. Tauri 注册表与实现必须一致。
for (const fn of tauriFns) {
  if (!registered.has(fn)) fail(`Tauri 命令 ${fn} 未在 generate_handler 中注册`);
}
for (const name of registered) {
  if (!tauriFns.has(name)) fail(`generate_handler 注册了不存在的命令 ${name}`);
}

// 2. 前端只能调用已注册的 Tauri 命令。
for (const name of bridgeCalls) {
  if (!registered.has(name)) fail(`前端 bridge 调用了未注册的 Tauri 命令 ${name}`);
}

// 3. CLI 能解析的命令必须出现在 /help 中（/exit 是 /quit 的别名）。
for (const command of cliCommands) {
  if (command === '/exit') continue;
  if (!helpCommands.has(command)) fail(`CLI 命令 ${command} 未出现在 /help`);
}

// CLI 会话能力的关键参数也必须存在，避免只留了命令名、参数被漏掉。
const cliContracts = [
  ['--pinned', '筛选：置顶'],
  ['--low', '筛选：低分'],
  ['--recent', '筛选：最近 7 天'],
  ['--sort', '排序'],
  ['--limit', '数量限制'],
  ['--below', '错题本阈值'],
  ['--yes', '删除确认'],
  ['markdown', '导出 Markdown'],
  ['json', '导出 JSON'],
];
for (const [token, label] of cliContracts) {
  if (!cliSrc.includes(token)) fail(`[CLI] 缺少${label}（${token}）`);
}

// 4. 逐项检查三端能力覆盖。
const rows = [];
for (const capability of capabilities) {
  const missingTauri = missingFrom(registered, capability.tauri);
  const missingBridge = missingFrom(bridgeMethods, capability.bridge);
  const missingCli = missingFrom(cliCommands, capability.cli);

  for (const name of missingTauri) fail(`[${capability.label}] Tauri 缺少 ${name}`);
  for (const name of missingBridge) fail(`[${capability.label}] 前端缺少 ${name}()`);
  for (const name of missingCli) fail(`[${capability.label}] CLI 缺少 ${name}`);

  const ok = missingTauri.length + missingBridge.length + missingCli.length === 0;
  rows.push({
    ok,
    label: capability.label,
    tauri: missingTauri.length ? `缺少 ${missingTauri.join(',')}` : 'OK',
    bridge: missingBridge.length ? `缺少 ${missingBridge.join(',')}` : 'OK',
    cli: capability.cli.length
      ? missingCli.length
        ? `缺少 ${missingCli.join(',')}`
        : 'OK'
      : (capability.note ?? '不适用'),
  });
}

const width = Math.max(...rows.map((row) => [...row.label].length), 20);
console.log('');
console.log('CLI / App 功能对齐检查');
console.log('-'.repeat(width + 48));
console.log(
  `${'能力'.padEnd(width)}  ${'Tauri'.padEnd(16)} ${'Bridge'.padEnd(16)} CLI`,
);
for (const row of rows) {
  console.log(
    `${row.label.padEnd(width)}  ${row.tauri.padEnd(16)} ${row.bridge.padEnd(16)} ${row.cli}`,
  );
}
console.log('-'.repeat(width + 48));

if (failures.length) {
  console.error(`\n发现 ${failures.length} 处不对齐：`);
  for (const message of failures) console.error(`- ${message}`);
  process.exit(1);
}

console.log(`\n通过：${rows.length} 项能力在三端均已覆盖。`);
