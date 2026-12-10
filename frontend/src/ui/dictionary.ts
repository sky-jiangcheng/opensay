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
import { languageName, t, uiLanguageName } from '../i18n';
import { el, byId } from '../lib/dom';
import { setIcon, type IconName } from '../icons';
import { store } from '../state/store';

export interface WordEntry {
  word: string;
  phonetic: string;
  part_of_speech: string;
  meaning: string;
  example: string;
  example_zh: string;
  /** 词形变化，每条形如「过去式 crunched」。 */
  forms?: string[];
  synonyms?: string[];
  antonyms?: string[];
  note: string;
}

/** 词典面板的两页：查词与翻译。 */
type DictPane = 'word' | 'translate';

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
let pane: DictPane = 'word';
let transSource = '';
let transResult = '';
let transBusy = false;

/** 选区浮层的关闭入口：浮层由 `bindSelectionLookup` 建，按钮由这里造。 */
let hidePopover: () => void = () => {};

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
  const tabs = el('div', 'dict-tabs');
  tabs.setAttribute('role', 'tablist');
  for (const [id, key] of [['word', 'dict.tabWord'], ['translate', 'dict.tabTranslate']] as const) {
    const tab = el('button', 'dict-tab');
    tab.id = `dict-tab-${id}`;
    tab.type = 'button';
    tab.setAttribute('role', 'tab');
    tab.textContent = t(key);
    tab.addEventListener('click', () => setPane(id));
    tabs.append(tab);
  }
  const close = el('button', 'icon-btn');
  close.id = 'btn-dict-close';
  setIcon(close, 'close');
  close.setAttribute('aria-label', t('dict.close'));
  close.addEventListener('click', () => toggleDictionary(false));
  head.append(tabs, close);
  panel.append(head);

  panel.append(buildWordPane(), buildTranslatePane());
  setPane(pane);
  renderBook();
  renderResult();
  renderTranslate();
}

/** 查词页：输入框 + 结果区 + 生词本。 */
function buildWordPane(): HTMLElement {
  const paneEl = el('div', 'dict-pane');
  paneEl.id = 'dict-pane-word';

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
  paneEl.append(search);

  const body = el('div', 'dict-body');
  body.id = 'dict-body';
  paneEl.append(body);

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
  paneEl.append(foot);
  return paneEl;
}

/** 翻译页：原文框 + 方向标签 + 结果区。 */
function buildTranslatePane(): HTMLElement {
  const paneEl = el('div', 'dict-pane');
  paneEl.id = 'dict-pane-translate';

  const box = el('div', 'dict-trans');
  const input = el('textarea', 'dict-trans-input');
  input.id = 'dict-trans-input';
  input.rows = 4;
  input.placeholder = t('dict.transHint');
  input.setAttribute('aria-label', t('dict.transHint'));
  input.value = transSource;
  input.addEventListener('input', () => {
    transSource = input.value;
    syncTransBar();
  });
  input.addEventListener('keydown', (e) => {
    if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) {
      e.preventDefault();
      void translatePassage();
    }
  });

  const bar = el('div', 'dict-trans-bar');
  const dir = el('span', 'dict-dir');
  dir.id = 'dict-dir';
  const go = el('button', 'btn btn--primary', t('dict.translate'));
  go.id = 'btn-dict-translate';
  go.addEventListener('click', () => void translatePassage());
  bar.append(dir, go);
  box.append(input, bar);
  paneEl.append(box);

  const body = el('div', 'dict-body');
  body.id = 'dict-trans-body';
  paneEl.append(body);
  return paneEl;
}

/** 切页：两页互斥，标签态与焦点跟着走。 */
function setPane(next: DictPane): void {
  pane = next;
  byId('dict-pane-word').classList.toggle('hidden', next !== 'word');
  byId('dict-pane-translate').classList.toggle('hidden', next !== 'translate');
  for (const id of ['word', 'translate'] as const) {
    const tab = byId(`dict-tab-${id}`);
    const on = id === next;
    tab.classList.toggle('active', on);
    tab.setAttribute('aria-selected', String(on));
  }
  syncTransBar();
  if (!byId('dict-panel').classList.contains('hidden')) focusPane();
}

function focusPane(): void {
  if (pane === 'translate') byId<HTMLTextAreaElement>('dict-trans-input').focus();
  else byId<HTMLInputElement>('dict-input').focus();
}

export function toggleDictionary(open?: boolean): void {
  const panel = byId('dict-panel');
  const next = open ?? panel.classList.contains('hidden');
  panel.classList.toggle('hidden', !next);
  syncButton(next);
  if (next) focusPane();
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
  setPane('word');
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

/**
 * 一组关系词：词形只做展示，近义/反义点一下就查。
 *
 * 空数组直接给一个空节点，调用方不必再判空——模型少给字段是常态。
 */
function relationRow(key: string, items: string[] | undefined, clickable: boolean): HTMLElement {
  const row = el('div', 'dict-rel');
  if (!items || items.length === 0) return row;
  row.append(el('span', 'dict-rel-label', t(key)));
  const chips = el('div', 'dict-rel-chips');
  for (const item of items) {
    const chip = clickable ? el('button', 'dict-chip') : el('span', 'dict-chip');
    chip.textContent = item;
    if (clickable && chip instanceof HTMLButtonElement) {
      chip.type = 'button';
      chip.title = t('dict.lookupWord', { word: item });
      chip.addEventListener('click', () => void lookup(item));
    }
    chips.append(chip);
  }
  row.append(chips);
  return row;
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

  // 词形 / 近义 / 反义：查词时最想顺手知道的三样东西，各占一行小标签。
  card.append(relationRow('dict.forms', current.forms, false));
  card.append(relationRow('dict.synonyms', current.synonyms, true));
  card.append(relationRow('dict.antonyms', current.antonyms, true));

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

/* -------------------------------------------------------------------------- */
/* 翻译                                                                         */
/* -------------------------------------------------------------------------- */

/** 中日韩字符：出现即按「外文 → 母语」翻，否则按「母语 → 外文」。 */
const CJK_RE = /[\u3040-\u30ff\u4e00-\u9fff\uac00-\ud7af]/;

/** 方向标签与按钮可用态：原文一变就跟着变。 */
function syncTransBar(): void {
  const text = transSource.trim();
  const toTarget = CJK_RE.test(text);
  const target = languageName(store.config?.app?.language);
  const native = uiLanguageName(store.config?.app?.ui_language);
  // 没输入就不摆方向：空框上写「英语 → 中文」只会让人以为方向已经定了。
  byId('dict-dir').textContent = text
    ? t('dict.direction', {
        from: toTarget ? native : target,
        to: toTarget ? target : native,
      })
    : '';
  byId<HTMLButtonElement>('btn-dict-translate').disabled = !text || transBusy;
}

/**
 * 翻译一段文本：不传参就用输入框里现有的内容。
 *
 * 方向在这里判，而不是让模型猜：界面上的方向标签和发给模型的指令同源，
 * 才不会出现「标签写着英 → 中、模型却按中 → 英 翻」这种事。
 */
export async function translatePassage(text?: string): Promise<void> {
  if (transBusy) return;
  const input = byId<HTMLTextAreaElement>('dict-trans-input');
  if (text !== undefined) input.value = text;
  const source = input.value.trim();
  if (!source) return;

  transSource = source;
  transBusy = true;
  setPane('translate');
  toggleDictionary(true);
  renderTranslate();
  syncTransBar();
  try {
    transResult = await api.translatePassage(source, !CJK_RE.test(source));
  } catch (e) {
    transResult = '';
    renderTransError(e);
  } finally {
    transBusy = false;
    syncTransBar();
  }
  if (transResult) renderTranslate();
}

/** 从对话里选中一段文字：打开翻译页并直接出结果。 */
export function openTranslate(text: string): void {
  void translatePassage(text);
}

function renderTranslate(): void {
  const body = byId('dict-trans-body');
  if (transBusy) {
    body.replaceChildren(el('div', 'dict-hint', t('dict.translating')));
    return;
  }
  if (!transResult) {
    body.replaceChildren(el('div', 'dict-hint', t('dict.transEmpty')));
    return;
  }

  const card = el('div', 'dict-trans-card');
  // 译文可能多段：用 pre-wrap 保住模型给的换行。
  card.append(el('div', 'dict-trans-text', transResult));

  const actions = el('div', 'dict-trans-actions');
  const copy = el('button', 'act-btn');
  copy.title = t('action.copy');
  copy.setAttribute('aria-label', t('action.copy'));
  setIcon(copy, 'copy');
  copy.addEventListener('click', () => {
    void navigator.clipboard?.writeText(transResult);
  });
  actions.append(copy);

  // 译文是中文时不朗读：TTS 按目标语言的音色念中文只会念错。
  if (!CJK_RE.test(transResult)) {
    const speak = el('button', 'act-btn');
    speak.title = t('dict.speak');
    speak.setAttribute('aria-label', t('dict.speak'));
    setIcon(speak, 'volume');
    speak.addEventListener('click', () => {
      void api.speak(transResult).catch(() => undefined);
    });
    actions.append(speak);
  }

  const again = el('button', 'act-btn', t('dict.retranslate'));
  again.addEventListener('click', () => void translatePassage(transSource));
  actions.append(again);

  card.append(actions);
  body.replaceChildren(card);
}

function renderTransError(error: unknown): void {
  const body = byId('dict-trans-body');
  const message = error instanceof Error ? error.message : String(error);
  body.replaceChildren(el('div', 'dict-error', t('dict.transFailed', { msg: message })));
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
/** 选区旁的一颗小按钮：图标 + 文案，点完就收起浮层。 */
function popoverButton(iconName: IconName, label: string, onClick: () => void): HTMLButtonElement {
  const btn = el('button', 'dict-popover-btn');
  btn.type = 'button';
  // setIcon 走 innerHTML；append 会把标记当纯文本插进去。
  setIcon(btn, iconName);
  btn.append(el('span', undefined, label));
  btn.addEventListener('click', () => {
    hidePopover();
    onClick();
  });
  return btn;
}

export function bindSelectionLookup(): void {
  const box = byId('messages');
  const pop = el('div', 'dict-popover hidden');
  pop.id = 'dict-popover';
  document.body.append(pop);

  const hide = (): void => {
    pop.classList.add('hidden');
  };
  hidePopover = hide;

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
      // 只有从对话正文里选出来的内容才提示；最多一条气泡的量，再长就别弹了。
      const anchor = selection.anchorNode;
      const inMessages =
        !!anchor &&
        box.contains(anchor.nodeType === Node.TEXT_NODE ? anchor.parentElement : anchor);
      if (!inMessages || text.length > 600) {
        hide();
        return;
      }

      // 选一个词 → 查词；选一句 → 翻译。两者并不互斥：单词也给翻译。
      const isWord = WORD_RE.test(text) && text.length <= 40;
      const rect = selection.getRangeAt(0).getBoundingClientRect();
      pop.replaceChildren();
      if (isWord) {
        pop.append(
          popoverButton('search', t('dict.lookupWord', { word: text }), () => {
            void lookup(text);
          }),
        );
      }
      pop.append(
        popoverButton('chat', t('dict.askTranslate'), () => {
          openTranslate(text);
        }),
      );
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
