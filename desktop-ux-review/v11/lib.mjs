/* 巡检基座：启动 Chrome、注入 IPC mock、截图 + 布局体检。 */
import { chromium } from '/Users/jiangcheng/Workspace/Script/hush-json/node_modules/playwright-core/index.mjs';
import fs from 'node:fs';
import path from 'node:path';

export const ROOT = path.dirname(new URL(import.meta.url).pathname);
export const SHOTS = path.join(ROOT, 'shots');
// APP_URL 可用环境变量指到别处：既指开发服务器（:5173），
// 也指打进 app 的那一份 dist（:5178），两边跑同一套巡检。
export const APP_URL = process.env.OPENSAY_APP_URL ?? 'http://localhost:5173/';
export const mockSrc = fs.readFileSync(path.join(ROOT, 'mock.js'), 'utf8');

export const results = {
  startedAt: new Date().toISOString(),
  shots: [],
  steps: [],
  scenarios: [],
};

export async function launch() {
  const browser = await chromium.launch({ channel: 'chrome', headless: true });
  return browser;
}

export async function newPage(browser, { controls = {}, viewport = { width: 1440, height: 900 }, lang = 'zh-CN' } = {}) {
  const context = await browser.newContext({
    viewport,
    locale: lang,
    timezoneId: 'Asia/Shanghai',
    permissions: ['clipboard-read', 'clipboard-write'],
    acceptDownloads: true,
    deviceScaleFactor: 1,
  });
  await context.addInitScript(
    ({ controls: c, src }) => {
      // 跨 reload 保留场景级控制项：sessionStorage 里的覆盖优先。
      let extra = {};
      try { extra = JSON.parse(sessionStorage.getItem('__opensay_controls') ?? '{}'); } catch { extra = {}; }
      window.__OPENSAY_MOCK_CONTROLS = { ...c, ...extra };
      // eslint-disable-next-line no-new-func
      new Function(src)();
    },
    { controls, src: mockSrc },
  );
  const page = await context.newPage();
  const log = { console: [], errors: [], failed: [], dialogs: [], downloads: [] };
  page.on('console', (m) => {
    if (m.type() === 'error' || m.type() === 'warning') log.console.push(`[${m.type()}] ${m.text()}`);
  });
  page.on('pageerror', (e) => log.errors.push(String(e?.stack ?? e)));
  page.on('requestfailed', (r) => log.failed.push(`${r.url()} ${r.failure()?.errorText ?? ''}`));
  page.on('dialog', async (d) => {
    log.dialogs.push(`${d.type()}: ${d.message()}`);
    await d.accept();
  });
  page.on('download', async (d) => {
    log.downloads.push(d.suggestedFilename());
    await d.cancel().catch(() => {});
  });
  page.__log = log;
  page.__since = { console: 0, errors: 0, failed: 0 };
  return page;
}

export async function goto(page) {
  await page.goto(APP_URL, { waitUntil: 'load' });
  await page.waitForSelector('#btn-new', { timeout: 10000 });
  await settle(page, 400);
}

export async function settle(page, ms = 250) {
  await page.waitForTimeout(ms);
}

/** 页面内布局体检：截断 / 重叠 / 出界 / 过小目标 / 无名按钮 / 坏图。 */
export async function audit(page) {
  return page.evaluate(() => {
    const out = { clipped: [], overlap: [], offscreen: [], tinyTarget: [], tinyText: [], truncated: [], brokenImg: [], unnamed: [], hscroll: [] };
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const visible = (el) => {
      const cs = getComputedStyle(el);
      if (cs.display === 'none' || cs.visibility === 'hidden' || Number(cs.opacity) === 0) return false;
      // 读屏专用（sr-only）根本不画在屏幕上，不参与版面体检。
      if (cs.clip && cs.clip !== 'auto' && /rect\(0px, 0px, 0px, 0px\)/.test(cs.clip)) return false;
      const r = el.getBoundingClientRect();
      return r.width > 0 && r.height > 0;
    };
    const desc = (el) => {
      let s = el.tagName.toLowerCase();
      if (el.id) s += '#' + el.id;
      const cls = typeof el.className === 'string' ? el.className.trim() : '';
      if (cls && !el.id) s += '.' + cls.split(/\s+/).slice(0, 3).join('.');
      const t = (el.textContent || '').trim().replace(/\s+/g, ' ').slice(0, 36);
      return s + (t ? ` "${t}"` : '');
    };
    const inScroller = (el) => {
      let node = el.parentElement;
      while (node && node !== document.body) {
        const cs = getComputedStyle(node);
        if ((cs.overflowY === 'auto' || cs.overflowY === 'scroll' || cs.overflowY === 'hidden') && node.clientHeight > 0) return true;
        node = node.parentElement;
      }
      return false;
    };
    /**
     * 元素被祖先滚动容器切掉的那部分，屏幕上根本不画。
     * 不扣掉它，重叠检测就会把「滚到画面外的历史消息」误报成压住顶栏。
     */
    const clipRects = (el) => {
      const list = [];
      let node = el.parentElement;
      while (node && node !== document.body) {
        const cs = getComputedStyle(node);
        const clipsY = cs.overflowY === 'hidden' || cs.overflowY === 'auto' || cs.overflowY === 'scroll' || cs.overflowY === 'clip';
        const clipsX = cs.overflowX === 'hidden' || cs.overflowX === 'auto' || cs.overflowX === 'scroll' || cs.overflowX === 'clip';
        if ((clipsY || clipsX) && node.clientHeight > 0 && node.clientWidth > 0) {
          const nr = node.getBoundingClientRect();
          list.push({
            top: clipsY ? nr.top : -Infinity,
            bottom: clipsY ? nr.bottom : Infinity,
            left: clipsX ? nr.left : -Infinity,
            right: clipsX ? nr.right : Infinity,
          });
        }
        node = node.parentElement;
      }
      return list;
    };
    /** 屏幕上真正可见的那块矩形。 */
    const visibleRect = (el) => {
      const r = el.getBoundingClientRect();
      let box = { top: r.top, bottom: r.bottom, left: r.left, right: r.right };
      for (const c of clipRects(el)) {
        box = {
          top: Math.max(box.top, c.top),
          bottom: Math.min(box.bottom, c.bottom),
          left: Math.max(box.left, c.left),
          right: Math.min(box.right, c.right),
        };
      }
      return box;
    };
    // 有弹层打开时，只检查弹层内部（遮罩下面的页面本来就被盖住）。
    const modal = Array.from(document.querySelectorAll('.modal-mask')).reverse().find((m) => !m.classList.contains('hidden'));
    const inScope = (el) => (modal ? modal.contains(el) : true);
    const all = Array.from(document.querySelectorAll('body *'));
    const interactive = (el) =>
      el.tagName === 'BUTTON' || el.tagName === 'INPUT' || el.tagName === 'SELECT' || el.tagName === 'TEXTAREA' ||
      ['button', 'tab', 'radio', 'menuitem', 'switch', 'checkbox', 'option'].includes(el.getAttribute('role') ?? '');
    const inter = [];
    for (const el of all) {
      if (!visible(el) || !inScope(el)) continue;
      const cs = getComputedStyle(el);
      const r = el.getBoundingClientRect();
      const directText = Array.from(el.childNodes).filter((n) => n.nodeType === 3).map((n) => n.textContent).join('').trim();
      const clipsX = cs.overflowX === 'hidden' || cs.overflowX === 'clip';
      if (directText) {
        if (el.scrollWidth > el.clientWidth + 2 && clipsX && cs.textOverflow !== 'ellipsis' && cs.whiteSpace !== 'nowrap') {
          out.clipped.push(`${desc(el)} scrollW=${el.scrollWidth} clientW=${el.clientWidth}`);
        }
        if (cs.whiteSpace === 'nowrap' && el.scrollWidth > el.clientWidth + 2 && clipsX && cs.textOverflow !== 'ellipsis') {
          out.clipped.push(`${desc(el)} (nowrap) scrollW=${el.scrollWidth} clientW=${el.clientWidth}`);
        }
        if (cs.textOverflow === 'ellipsis' && el.scrollWidth > el.clientWidth + 1) {
          out.truncated.push(`${desc(el)} "${directText.slice(0, 60)}"`);
        }
        if (parseFloat(cs.fontSize) < 11) out.tinyText.push(`${desc(el)} ${cs.fontSize}`);
      }
      if ((r.right > vw + 1 || r.bottom > vh + 1 || r.left < -1 || r.top < -1) && cs.position !== 'fixed' && !inScroller(el)) {
        out.offscreen.push(`${desc(el)} [${Math.round(r.left)},${Math.round(r.top)},${Math.round(r.right)},${Math.round(r.bottom)}]`);
      }
      if (interactive(el) && (r.width < 24 || r.height < 24) && el.tagName !== 'INPUT' && el.type !== 'checkbox') {
        out.tinyTarget.push(`${desc(el)} ${Math.round(r.width)}x${Math.round(r.height)}`);
      }
      if (el.tagName === 'BUTTON' && !(el.textContent || '').trim() && !el.getAttribute('aria-label') && !el.getAttribute('title')) {
        out.unnamed.push(desc(el));
      }
      if (el.scrollWidth > el.clientWidth + 2 && (cs.overflowX === 'auto' || cs.overflowX === 'scroll') && el.clientWidth > 0 && directText) {
        out.hscroll.push(`${desc(el)}`);
      }
      if (interactive(el)) inter.push(el);
    }
    for (const img of Array.from(document.images)) {
      if (visible(img) && img.complete && img.naturalWidth === 0) out.brokenImg.push(img.getAttribute('src') ?? '');
    }
    for (let i = 0; i < inter.length; i += 1) {
      for (let j = i + 1; j < inter.length; j += 1) {
        const a = inter[i];
        const b = inter[j];
        if (a.contains(b) || b.contains(a)) continue;
        // 只比屏幕上真画出来的那块：被滚动容器切掉的部分不算遮挡。
        const ra = visibleRect(a);
        const rb = visibleRect(b);
        const aw = ra.right - ra.left;
        const ah = ra.bottom - ra.top;
        const bw = rb.right - rb.left;
        const bh = rb.bottom - rb.top;
        if (aw <= 1 || ah <= 1 || bw <= 1 || bh <= 1) continue;
        const w = Math.min(ra.right, rb.right) - Math.max(ra.left, rb.left);
        const h = Math.min(ra.bottom, rb.bottom) - Math.max(ra.top, rb.top);
        if (w > 0 && h > 0) {
          const area = w * h;
          const smaller = Math.min(aw * ah, bw * bh);
          if (smaller > 0 && area / smaller > 0.3) out.overlap.push(`${desc(a)} × ${desc(b)}`);
        }
      }
    }
    return out;
  });
}

export async function shot(page, name, note = '') {
  await settle(page, 200);
  const file = `${name}.png`;
  await page.screenshot({ path: path.join(SHOTS, file) });
  const a = await audit(page);
  const log = page.__log;
  const fresh = {
    console: log.console.slice(page.__since.console),
    errors: log.errors.slice(page.__since.errors),
    failed: log.failed.slice(page.__since.failed),
  };
  page.__since = { console: log.console.length, errors: log.errors.length, failed: log.failed.length };
  const record = { name, file, note, anomalies: a, ...fresh };
  results.shots.push(record);
  return record;
}

let errSeq = 0;
export async function step(page, label, fn) {
  try {
    await fn();
    results.steps.push({ label, ok: true });
    return true;
  } catch (e) {
    // 只留第一行会把关键信息（strict mode / 元素不可见 / 哪个选择器）丢掉。
    const msg = String(e?.message ?? e).split('\n').slice(0, 8).join(' | ');
    results.steps.push({ label, ok: false, error: msg });
    errSeq += 1;
    await shot(page, `ERR-${String(errSeq).padStart(2, '0')}`, `步骤失败：${label}`);
    return false;
  }
}

export function save() {
  fs.writeFileSync(path.join(ROOT, 'checks-v11.json'), JSON.stringify(results, null, 2));
}
