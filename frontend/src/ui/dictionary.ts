/**
 * 词典：练习中随手查词。
 *
 * 练口语时最容易卡住的是「想说的那个词不会表达」。这个面板解决的就是这一下：
 * - 在对话里选中一个词，旁边浮出「查这个词」，点一下就出释义；
 * - 也可以直接输入要查的词；
 * - 查过的词自动收进生词本，下一轮还能翻出来复习。
 *
 * 释义由后端问模型拿（前端只负责呈现与缓存），所以词典跟着你配的模型走。
 */
import { api } from '../bridge';
import { t } from '../i18n';
import { el, byId } from '../lib/dom';
import { setIcon } from '../icons';

export interface WordEntry {
  word: string;
  phonetic: string;
  part_of_speech: string;
  meaning: string;
  example: string;
  example_zh: string;
  note: string;
}

const BOOK_KEY = 'opensay.wordbook';

/** 生词本条目：释义只留一份摘要，够复习就行。 */
interface BookItem {
  word: string;
  phonetic: string;
  meaning: string;
  at: number;
}

let current: WordEntry | null = null;
let busy = false;

/* -------------------------------------------------------------------------- */
/* 生词本                                                                       */
/* -------------------------------------------------------------------------- */

function readBook(): BookItem[] {
  try {
    const raw = localStorage.getItem(BOOK_KEY);
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed.filter(
      (item): item is BookItem =>
        !!item &&
        typeof item === 'object' &&
        typeof (item as BookItem).word === 'string',
    );
  } catch {
    return [];
  }
}

function writeBook(items: BookItem[]): void {
  try {
    localStorage.setItem(BOOK_KEY, JSON.stringify(items));
  } catch {
    /* 隐私模式下写不进去，忽略即可 */
  }
}

function inBook(word: string): boolean {
  const key = word.trim().toLowerCase();
  return readBook().some((item) => item.word.toLowerCase() === key);
}

function toggleBook(entry: WordEntry): void {
  const key = entry.word.trim().toLowerCase();
  const items = readBook();
  const index = items.findIndex((item) => item.word.toLowerCase() === key);
  if (index >= 0) {
    items.splice(index, 1);
  } else {
    items.unshift({
      word: entry.word,
      phonetic: entry.phonetic,
      meaning: entry.meaning,
      at: Date.now(),
    });
  }
  writeBook(items);
  renderBook();
  renderResult();
}

/* -------------------------------------------------------------------------- */
/* 面板                                                                         */
/* -------------------------------------------------------------------------- */

export function mountDictionary(): void {
  const panel = byId('dict-panel');
  panel.replaceChildren();

  const head = el('div', 'dict-head');
  head.append(el('div', 'dict-title', t('dict.title')));
  const close = el('button', 'icon-btn');
  close.id = 'btn-dict-close';
  setIcon(close, 'close');
  close.setAttribute('aria-label', t('dict.close'));
  close.addEventListener('click', () => toggleDictionary(false));
  head.append(close);
  panel.append(head);

  const search = el('div', 'dict-search');
  const input = el('input', 'dict-input');
  input.id = 'dict-input';
  input.type = 'search';
  input.placeholder = t('dict.placeholder');
  input.setAttribute('aria-label', t('dict.placeholder'));
  input.addEventListener('keydown', (e) => {
    if (e.key === 'Enter') {
      e.preventDefault();
      void lookup(input.value);
    }
  });
  const go = el('button', 'btn btn--primary', t('dict.lookup'));
  go.id = 'btn-dict-go';
  go.addEventListener('click', () => void lookup(input.value));
  search.append(input, go);
  panel.append(search);

  const body = el('div', 'dict-body');
  body.id = 'dict-body';
  panel.append(body);

  const foot = el('div', 'dict-foot');
  const bookHead = el('div', 'dict-book-head');
  bookHead.append(el('span', undefined, t('dict.book')));
  const clear = el('button', 'dict-link', t('dict.clear'));
  clear.id = 'btn-dict-clear';
  clear.addEventListener('click', () => {
    writeBook([]);
    renderBook();
    renderResult();
  });
  bookHead.append(clear);
  foot.append(bookHead);
  const book = el('div', 'dict-book');
  book.id = 'dict-book';
  foot.append(book);
  panel.append(foot);

  renderBook();
  renderResult();
}

export function toggleDictionary(open?: boolean): void {
  const panel = byId('dict-panel');
  const next = open ?? panel.classList.contains('hidden');
  panel.classList.toggle('hidden', !next);
  syncButton(next);
  if (next) {
    byId<HTMLInputElement>('dict-input').focus();
  }
}

/** 顶栏那颗按钮的状态：图标含义、提示语、按下态。 */
function syncButton(open: boolean): void {
  const btn = byId('btn-dict');
  btn.classList.toggle('on', open);
  btn.title = open ? t('dict.close') : t('dict.open');
  btn.setAttribute('aria-label', btn.title);
}

/** 切换界面语言后重绘：面板里的文案都是运行时拼出来的，不受 applyI18n 管。 */
export function refreshDictionary(): void {
  const open = dictionaryOpen();
  mountDictionary();
  syncButton(open);
}

export function dictionaryOpen(): boolean {
  return !byId('dict-panel').classList.contains('hidden');
}

/* -------------------------------------------------------------------------- */
/* 查词                                                                         */
/* -------------------------------------------------------------------------- */

/** 查一个词：调用后端拿词典条目，并渲染出来。 */
export async function lookup(word: string): Promise<void> {
  const target = word.trim();
  if (!target || busy) return;
  busy = true;
  toggleDictionary(true);
  renderLoading(target);
  try {
    const entry = await api.defineWord(target);
    current = entry;
    renderResult();
  } catch (e) {
    current = null;
    renderError(target, e);
  } finally {
    busy = false;
  }
}

/* -------------------------------------------------------------------------- */
/* 渲染                                                                         */
/* -------------------------------------------------------------------------- */

function renderLoading(word: string): void {
  const body = byId('dict-body');
  body.replaceChildren(el('div', 'dict-hint', t('dict.loading', { word })));
}

function renderError(word: string, error: unknown): void {
  const body = byId('dict-body');
  const message = error instanceof Error ? error.message : String(error);
  body.replaceChildren(el('div', 'dict-error', t('dict.failed', { word, msg: message })));
}

function renderResult(): void {
  const body = byId('dict-body');
  if (!current) {
    body.replaceChildren(el('div', 'dict-hint', t('dict.hint')));
    return;
  }

  const card = el('div', 'dict-card');

  const head = el('div', 'dict-card-head');
  head.append(el('span', 'dict-word', current.word));
  if (current.part_of_speech) {
    head.append(el('span', 'dict-pos', current.part_of_speech));
  }
  const actions = el('div', 'dict-card-actions');

  const speak = el('button', 'act-btn');
  speak.title = t('dict.speak');
  speak.setAttribute('aria-label', t('dict.speak'));
  setIcon(speak, 'volume');
  speak.addEventListener('click', () => {
    void api.speak(current?.word ?? '').catch(() => undefined);
  });
  actions.append(speak);

  const star = el('button', 'act-btn');
  const saved = inBook(current.word);
  star.title = saved ? t('dict.remove') : t('dict.save');
  star.setAttribute('aria-label', star.title);
  star.classList.toggle('on', saved);
  setIcon(star, saved ? 'book' : 'plus');
  star.addEventListener('click', () => toggleBook(current as WordEntry));
  actions.append(star);

  head.append(actions);
  card.append(head);

  if (current.phonetic) card.append(el('div', 'dict-phonetic', current.phonetic));
  card.append(el('div', 'dict-meaning', current.meaning));

  if (current.example) {
    const ex = el('div', 'dict-example');
    ex.append(el('div', 'dict-example-en', current.example));
    if (current.example_zh) ex.append(el('div', 'dict-example-zh', current.example_zh));
    card.append(ex);
  }

  if (current.note) {
    const note = el('div', 'dict-note');
    note.append(el('span', 'dict-note-label', t('dict.note')));
    note.append(el('span', undefined, current.note));
    card.append(note);
  }

  body.replaceChildren(card);
}

function renderBook(): void {
  const book = byId('dict-book');
  const items = readBook();
  if (items.length === 0) {
    book.replaceChildren(el('div', 'dict-hint small', t('dict.bookEmpty')));
    return;
  }
  const list = el('div', 'dict-book-list');
  for (const item of items) {
    const row = el('button', 'dict-book-item');
    row.type = 'button';
    const head = el('div', 'dict-book-word');
    head.append(el('span', undefined, item.word));
    if (item.phonetic) head.append(el('span', 'dict-book-ipa', item.phonetic));
    row.append(head);
    if (item.meaning) row.append(el('div', 'dict-book-meaning', item.meaning));
    row.addEventListener('click', () => void lookup(item.word));
    list.append(row);
  }
  book.replaceChildren(list);
}

/* -------------------------------------------------------------------------- */
/* 选中即查                                                                     */
/* -------------------------------------------------------------------------- */

const WORD_RE = /^[A-Za-z][A-Za-z'-]*$/;

/**
 * 在对话里选中一个单词 → 旁边浮出「查这个词」。
 *
 * 只认单个英文单词：选中一整句去查词没有意义，反而打断练习节奏。
 */
export function bindSelectionLookup(): void {
  const box = byId('messages');
  const pop = el('div', 'dict-popover hidden');
  pop.id = 'dict-popover';
  document.body.append(pop);

  const hide = (): void => {
    pop.classList.add('hidden');
  };

  document.addEventListener('mousedown', (e) => {
    if (!pop.contains(e.target as Node)) hide();
  });

  box.addEventListener('mouseup', () => {
    window.setTimeout(() => {
      const selection = window.getSelection();
      const text = selection?.toString().trim() ?? '';
      if (!selection || selection.isCollapsed || !text) {
        hide();
        return;
      }
      // 只有从对话正文里选出来的词才提示。
      const anchor = selection.anchorNode;
      const inMessages = !!anchor && box.contains(anchor.nodeType === Node.TEXT_NODE ? anchor.parentElement : anchor);
      if (!inMessages || !WORD_RE.test(text)) {
        hide();
        return;
      }

      const rect = selection.getRangeAt(0).getBoundingClientRect();
      pop.replaceChildren();
      const btn = el('button', 'dict-popover-btn');
      btn.type = 'button';
      // icon() 返回的是字符串，必须走 innerHTML；append 会把它当纯文本插进去。
      setIcon(btn, 'search');
      btn.append(el('span', undefined, t('dict.lookupWord', { word: text })));
      btn.addEventListener('click', () => {
        hide();
        void lookup(text);
      });
      pop.append(btn);
      pop.classList.remove('hidden');

      // 贴着选区显示，别跑到屏幕外。
      const width = pop.offsetWidth || 160;
      const left = Math.min(Math.max(8, rect.left), window.innerWidth - width - 8);
      const top = rect.bottom + 6;
      pop.style.left = `${left}px`;
      pop.style.top = `${top}px`;
    }, 0);
  });
}
