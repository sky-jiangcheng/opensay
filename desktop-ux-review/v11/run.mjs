/* 全界面巡检：按场景逐屏点击、截图、体检。用法：node run.mjs [S01 S02 …] */
import {
  launch, newPage, goto, shot, step, settle, results, save,
} from './lib.mjs';

const scenarios = [];
const scenario = (id, title, fn, opts = {}) => scenarios.push({ id, title, fn, opts });

const only = process.argv.slice(2);
const pick = (s) => only.length === 0 || only.includes(s.id);

const type = async (page, text) => {
  await page.fill('#input', text);
};
const enter = async (page) => {
  await page.press('#input', 'Enter');
};
const waitScore = async (page, n) => {
  await page.waitForFunction((k) => document.querySelectorAll('.answer-score').length >= k, n, { timeout: 8000 });
  await settle(page, 300);
};
/** 一轮收尾：状态回到待作答、没有打分行 / 思考行 / 错误卡。 */
const waitRoundDone = async (page) => {
  await page.waitForFunction(
    () => !document.querySelector('#state-pill.busy') && !document.querySelector('.thinking-row') && !document.querySelector('.error-card') && document.querySelector('#state-pill')?.textContent?.trim() === '待作答',
    null,
    { timeout: 12000 },
  );
  await settle(page, 400);
};
const openSettings = async (page) => {
  // 面板已经开着就别再点那颗被遮罩挡住的齿轮。
  const open = await page.evaluate(
    () => !document.querySelector('#settings-mask').classList.contains('hidden'),
  );
  if (!open) await page.click('#btn-settings');
  await page.waitForSelector('#settings-mask:not(.hidden)');
  await settle(page, 200);
};
const closeSettings = async (page) => {
  await page.keyboard.press('Escape');
  await settle(page, 150);
};
/** 设置被改脏时：把「未保存」确认条丢弃，面板才算真正关掉。 */
const discardIfDirty = async (page) => {
  const dirty = await page.evaluate(() => {
    const bar = document.querySelector('#settings-unsaved');
    return !!bar && !bar.classList.contains('hidden');
  });
  if (!dirty) return false;
  await page.click('#btn-discard-settings');
  await settle(page, 200);
  return true;
};

// ---------------------------------------------------------------------------
scenario('S01', '首次启动与欢迎页（空数据）', async (page) => {
  await goto(page);
  await shot(page, '01-welcome-light', '空数据欢迎页：角色选择器、维度、示例话题、输入区');
  await step(page, '默认窗口 960×720', async () => {
    await page.setViewportSize({ width: 960, height: 720 });
    await shot(page, '01b-welcome-default-960x720', 'tauri.conf 默认窗口尺寸');
    await page.setViewportSize({ width: 1440, height: 900 });
  });
  await step(page, '模板行展开/收起', async () => {
    await page.click('#btn-templates');
    await page.waitForSelector('.template-row');
    await shot(page, '02-templates-row', '点击「模板」后弹出的话题模板行');
    await page.click('#btn-templates');
  });
  await step(page, '工具条收起/展开', async () => {
    await page.click('#btn-tools');
    await shot(page, '03-tools-closed', '收起更多工具');
    await page.click('#btn-tools');
  });
  await step(page, '侧栏收起/展开', async () => {
    await page.click('#btn-collapse');
    await shot(page, '04-sidebar-collapsed', '侧栏整体隐藏');
    await page.click('#btn-collapse');
  });
  await step(page, '换角色：妈妈', async () => {
    await page.click('.role-btn:nth-child(3)');
    await shot(page, '05-role-mum', '选妈妈：关系说明与开场话题随之变化');
  });
  await step(page, '英文界面', async () => {
    await openSettings(page);
    await page.click('.rail-item[data-section="appearance"]');
    await page.click('#f-ui-lang [data-value="en"]');
    await shot(page, '06-settings-en-appearance', '设置 → 外观（英文）');
    await closeSettings(page);
    await shot(page, '07-welcome-en', '欢迎页（英文）');
  });
  await step(page, '深色主题', async () => {
    await openSettings(page);
    await page.click('.rail-item[data-section="appearance"]');
    await page.click('#f-theme [data-value="dark"]');
    await shot(page, '08-settings-dark-appearance', '设置 → 外观（深色，英文）');
    await closeSettings(page);
    await shot(page, '09-welcome-dark-en', '欢迎页（深色，英文）');
  });
  await step(page, '切回中文 / 跟随系统', async () => {
    await openSettings(page);
    await page.click('.rail-item[data-section="appearance"]');
    await page.click('#f-ui-lang [data-value="zh"]');
    await page.click('#f-theme [data-value="system"]');
    await closeSettings(page);
  });
  await step(page, '最小窗口 720×560', async () => {
    await page.setViewportSize({ width: 720, height: 560 });
    await goto(page);
    await shot(page, '10-welcome-min-720', '最小窗口下的欢迎页');
  });
  await step(page, '中等窗口 900×700', async () => {
    await page.setViewportSize({ width: 900, height: 700 });
    await goto(page);
    await shot(page, '11-welcome-900', '900×700 欢迎页');
  });
}, { controls: { seed: 'none' } });

// ---------------------------------------------------------------------------
scenario('S02', '陪练主流程：提交 → 评分 → 修改 → 放行 → 轨迹 → 洞察', async (page) => {
  await goto(page);
  await shot(page, '20-first-run-with-history', '有历史会话的启动态');
  await step(page, '开始会话', async () => {
    await type(page, 'Describe your weekend');
    await enter(page);
    await page.waitForSelector('.msg-coach .bubble:not(.typing)');
    await settle(page, 300);
    await shot(page, '21-session-started', '会话建立：用户气泡 + 角色开场白，顶栏显示轮次与达标线');
  });
  await step(page, '第一次作答：72 分需要修改', async () => {
    await page.evaluate(() => { window.__opensayMock.controls.nextTotals = [72]; });
    await type(page, 'Last weekend I go to the park with my family and we have a picnic.');
    await enter(page);
    await waitScore(page, 1);
    await page.waitForSelector('.msg-hint');
    await shot(page, '22-score-needs-correction', '72 分：评分胶囊、系统提示「还需要修改」、小译中文提示');
  });
  await step(page, '展开评分明细', async () => {
    await page.click('.answer-score .score-pill');
    await page.waitForSelector('.score-detail:not(.hidden)');
    await shot(page, '23-score-detail-open', '展开：四维分数条、评语、改进建议、升级表达');
  });
  await step(page, '照抄升级表达', async () => {
    await page.click('.score-upgrade-line .score-upgrade-use');
    await shot(page, '24-upgrade-filled', '「照抄这句」填入输入框');
  });
  await step(page, '第二次作答：88 分达标 → 老师回复 → 下一轮', async () => {
    await page.evaluate(() => { window.__opensayMock.controls.nextTotals = [88]; });
    await enter(page);
    await waitScore(page, 2);
    await waitRoundDone(page);
    await shot(page, '25-round-complete-next', '88 分达标：皇冠、老师英文回复、「本轮完成，已进入下一轮」、当前问题卡');
  });
  await step(page, '轨迹视图', async () => {
    await page.click('#tab-timeline');
    await page.waitForSelector('.tl-chart-svg');
    await shot(page, '26-timeline', '练习轨迹：统计条 + 得分折线 + 达标线');
    await page.click('.tl-detail-toggle');
    await shot(page, '27-timeline-details', '展开状态机明细');
  });
  await step(page, '洞察：错题', async () => {
    await page.click('#tab-insights');
    await page.waitForSelector('#insights-panel-mistakes:not(.hidden)');
    await settle(page, 400);
    await shot(page, '28-insights-mistakes', '洞察 → 错题：低分轮次列表');
  });
  await step(page, '洞察：进步', async () => {
    await page.click('#insights-tab-progress');
    await page.waitForSelector('.progress-stats');
    await settle(page, 400);
    await shot(page, '29-insights-progress', '洞察 → 进步：统计卡、14 天柱状图、维度平均、小译提示');
  });
  await step(page, '洞察：评估', async () => {
    await page.click('#insights-tab-assessment');
    await page.waitForSelector('.assessment-head');
    await settle(page, 500);
    await shot(page, '30-insights-assessment', '洞察 → 评估：折叠态');
    await page.click('.assessment-head');
    await shot(page, '31-assessment-expanded', '评估展开：区间、依据、优缺点、推荐');
  });
  await step(page, '一键应用评估', async () => {
    await page.click('.assessment-apply');
    await shot(page, '32-assessment-applied', '一键应用：换角色 + 填话题');
  });
  await step(page, '回到对话', async () => {
    await page.click('#tab-chat');
    await shot(page, '33-chat-after-insights', '回到对话视图');
  });
}, { controls: { seed: 'rich' } });

// ---------------------------------------------------------------------------
scenario('S03', '异常与边界：次数用尽放行、评分失败、收尾失败、自由对话失败、模式切换', async (page) => {
  await goto(page);
  await step(page, '次数用尽 → 最佳努力放行', async () => {
    await page.evaluate(() => { window.__opensayMock.controls.nextTotals = [60, 65, 70]; });
    await type(page, 'Talk about a mistake you made');
    await enter(page);
    await page.waitForSelector('.msg-coach .bubble:not(.typing)');
    for (let i = 1; i <= 3; i += 1) {
      await type(page, `Attempt number ${i}: I make a mistake last week and I learn from it.`);
      await enter(page);
      await waitScore(page, i);
      if (i < 3) {
        await page.waitForFunction(() => !document.querySelector('#state-pill.busy'), null, { timeout: 8000 });
        await settle(page, 400);
      }
    }
    await waitRoundDone(page);
    await shot(page, '40-released-after-max-attempts', '三次未达标：未达标放行、提示「已达最大修改次数」、进入下一轮');
  });
  await step(page, '评分失败 → 行内错误卡 → 重试', async () => {
    await page.keyboard.press('Meta+t');
    await settle(page, 300);
    await type(page, 'Describe your favorite food');
    await enter(page);
    await page.waitForSelector('.msg-coach .bubble:not(.typing)');
    await page.evaluate(() => { window.__opensayMock.controls.failScore = true; });
    await type(page, 'I like dumplings very much.');
    await enter(page);
    await page.waitForSelector('.error-card', { timeout: 8000 });
    await shot(page, '41-score-error-card', '评分失败：可操作错误卡（重试评分 / 重新开始本轮 / 打开设置）');
    await page.evaluate(() => { window.__opensayMock.controls.failScore = false; window.__opensayMock.controls.nextTotals = [86]; });
    await page.click('.error-card .error-btn:first-child');
    await waitScore(page, 1);
    await waitRoundDone(page);
    await shot(page, '42-score-retry-ok', '重试成功：无重复气泡');
  });
  await step(page, '收尾失败 → 继续下一轮', async () => {
    await page.keyboard.press('Meta+t');
    await settle(page, 300);
    await type(page, 'Introduce yourself');
    await enter(page);
    await page.waitForSelector('.msg-coach .bubble:not(.typing)');
    await page.evaluate(() => { window.__opensayMock.controls.failFeedback = true; window.__opensayMock.controls.nextTotals = [90]; });
    await type(page, 'My name is Kou and I am a student who loves English.');
    await enter(page);
    await page.waitForSelector('.error-card', { timeout: 10000 });
    await shot(page, '43-finish-failed', '评分完成但老师回复失败：错误卡提供「继续下一轮」');
    await page.evaluate(() => { window.__opensayMock.controls.failFeedback = false; });
    await page.click('.error-card .error-btn');
    await page.waitForFunction(() => !document.querySelector('.error-card') && !document.querySelector('#state-pill.busy'), null, { timeout: 8000 });
    await settle(page, 400);
    await shot(page, '44-continue-next', '继续下一轮成功');
  });
  await step(page, '自由对话：欢迎页 → 失败 → 重试', async () => {
    await page.click('#mode-free');
    await settle(page, 500);
    await shot(page, '45-free-welcome', '切到自由对话：独立欢迎页，无评分维度');
    await page.evaluate(() => { window.__opensayMock.controls.failChat = true; });
    await type(page, 'I watched a great movie last night.');
    await enter(page);
    await page.waitForSelector('.error-card', { timeout: 8000 });
    await shot(page, '46-free-chat-error', '自由对话失败：错误卡（重试 / 打开设置）');
    await page.evaluate(() => { window.__opensayMock.controls.failChat = false; });
    await page.click('.error-card .error-btn:first-child');
    await page.waitForFunction(() => document.querySelectorAll('.msg-coach .bubble:not(.typing)').length >= 1, null, { timeout: 8000 });
    await settle(page, 400);
    await shot(page, '47-free-chat-ok', '自由对话成功：老师回复');
  });
  await step(page, '切回陪练：恢复最近一段陪练会话', async () => {
    await page.click('#mode-coach');
    await settle(page, 800);
    await shot(page, '48-mode-back-to-coach', '切回陪练：恢复最近的陪练会话');
  });
}, { controls: { seed: 'rich' } });

// ---------------------------------------------------------------------------
scenario('S04', '会话列表：行菜单、置顶、重命名、导出、复盘、删除、搜索筛选、恢复', async (page) => {
  await goto(page);
  await shot(page, '50-sidebar-sessions', '侧栏：置顶分组、日期分组、模式徽标');
  let rowText = 'Introduce yourself';
  const row = () => page.locator('.session-row', { hasText: rowText }).first();
  const openMenu = async () => {
    await row().hover();
    await row().locator('.row-more').click();
    await row().locator('.row-menu:not(.hidden)').waitFor();
  };
  await step(page, '行菜单', async () => {
    await openMenu();
    await shot(page, '51-row-menu', '会话行「⋯」菜单');
  });
  await step(page, '置顶', async () => {
    await row().locator('.row-menu-item', { hasText: '置顶' }).click();
    await settle(page, 400);
    await shot(page, '52-pinned-moved', '置顶后会话移入置顶分组');
  });
  await step(page, '重命名', async () => {
    await openMenu();
    await row().locator('.row-menu-item', { hasText: '重命名' }).click();
    await page.locator('.rename-input').waitFor();
    await shot(page, '53-rename-inline', '行内重命名输入框');
    await page.locator('.rename-input').fill('My introduction (renamed)');
    await page.keyboard.press('Enter');
    await settle(page, 400);
    rowText = 'My introduction';
    await shot(page, '54-renamed', '重命名完成');
  });
  await step(page, '导出 Markdown / JSON', async () => {
    await openMenu();
    const dl = page.waitForEvent('download');
    await row().locator('.row-menu-item', { hasText: '导出 Markdown' }).click();
    await dl;
    await openMenu();
    const dl2 = page.waitForEvent('download');
    await row().locator('.row-menu-item', { hasText: '导出 JSON' }).click();
    await dl2;
  });
  await step(page, '列表底部的菜单不被裁掉', async () => {
    // 菜单是绝对定位在侧栏里的：贴底的行如果菜单往下开，
    // 会被滚动容器裁掉，六项一个都点不着。
    await page.evaluate(() => {
      const scroll = document.getElementById('session-list');
      scroll.scrollTop = scroll.scrollHeight;
    });
    await settle(page, 300);
    const rows = page.locator('.session-row');
    const total = await rows.count();
    await rows.nth(total - 1).locator('.row-more').click();
    await settle(page, 250);
    const check = await page.evaluate(() => {
      const scroll = document.getElementById('session-list').getBoundingClientRect();
      const menu = document.querySelector('.row-menu:not(.hidden)');
      if (!menu) return { ok: false, why: '菜单没打开' };
      const mr = menu.getBoundingClientRect();
      const items = Array.from(menu.querySelectorAll('.row-menu-item')).map((i) => i.getBoundingClientRect());
      const outside = items.filter((r) => r.top < scroll.top - 1 || r.bottom > scroll.bottom + 1).length;
      return {
        ok: outside === 0 && mr.top >= scroll.top - 1 && mr.bottom <= scroll.bottom + 1,
        outside,
        menu: [Math.round(mr.top), Math.round(mr.bottom)],
        scroll: [Math.round(scroll.top), Math.round(scroll.bottom)],
      };
    });
    if (!check.ok) throw new Error(`菜单被裁掉：${JSON.stringify(check)}`);
    await shot(page, '54b-row-menu-flip-up', '列表底部那行：菜单改为向上展开，六项全可见');
    await page.keyboard.press('Escape');
    await settle(page, 150);
  });
  await step(page, '复盘弹层', async () => {
    await openMenu();
    await row().locator('.row-menu-item', { hasText: '复盘' }).click();
    await page.waitForSelector('#review-mask:not(.hidden)');
    await shot(page, '55-review-loading', '复盘：加载态');
    await page.waitForSelector('.review', { timeout: 8000 });
    await shot(page, '56-review-result', '复盘结果：总评、亮点、问题卡、下一步、推荐话题');
    await page.click('.review-issue .score-upgrade-use');
    await shot(page, '57-review-use-better', '「照抄这句」填入输入框（弹层仍开着）');
    await page.click('#btn-refresh-review');
    await page.waitForSelector('.review', { timeout: 8000 });
    await page.keyboard.press('Escape');
    await settle(page, 200);
    await shot(page, '58-review-closed', 'Esc 关闭复盘');
  });
  await step(page, '删除（原生确认框）', async () => {
    await openMenu();
    await row().locator('.row-menu-item.danger').click();
    await settle(page, 500);
    await shot(page, '59-deleted', '确认后删除会话');
  });
  await step(page, '搜索无结果 / 筛选 / 排序', async () => {
    await page.fill('#session-search', 'zzzz');
    await settle(page, 500);
    await shot(page, '60-search-empty', '搜索无结果空态');
    await page.fill('#session-search', '');
    await page.selectOption('#session-filter', 'pinned');
    await settle(page, 400);
    await shot(page, '61-filter-pinned', '筛选：置顶');
    await page.selectOption('#session-filter', 'low_score');
    await settle(page, 400);
    await shot(page, '62-filter-low-score', '筛选：有低分');
    await page.selectOption('#session-filter', 'all');
    await page.selectOption('#session-sort', 'topic');
    await settle(page, 400);
    await shot(page, '63-sort-topic', '排序：名称');
  });
  await step(page, '恢复有历史的会话', async () => {
    await page.locator('.session-row', { hasText: 'Describe your weekend' }).first().locator('.session-main').click();
    await settle(page, 900);
    await shot(page, '64-restored-session', '恢复会话：历史回放、评分挂回回答、小译气泡、当前问题卡');
    await page.locator('.answer-score .score-pill').first().click();
    await shot(page, '65-restored-score-detail', '历史评分展开（无评语，有升级表达）');
  });
  await step(page, '打开空会话', async () => {
    await page.locator('.session-row', { hasText: 'Write an email' }).first().locator('.session-main').click();
    await settle(page, 800);
    await shot(page, '66-empty-session-restored', '没有消息的会话：空态插画 + 恢复提示');
  });
  await step(page, '恢复失败', async () => {
    await page.evaluate(() => { window.__opensayMock.controls.failRestore = true; });
    // 这条会话前面没被改名也没被删：用「Describe a trip」那条。
    await page.locator('.session-row', { hasText: 'Describe a trip' }).first().locator('.session-main').click();
    await settle(page, 600);
    await shot(page, '67-restore-failed', '恢复失败：系统提示');
  });
}, { controls: { seed: 'rich' } });

// ---------------------------------------------------------------------------
scenario('S04b', '会话列表：超过 50 条时「加载更多」', async (page) => {
  await goto(page);
  await shot(page, '70-load-more', '60+ 会话：列表尾部「加载更多」');
  await page.click('.side-more');
  await settle(page, 500);
  await shot(page, '71-load-more-clicked', '点击后加载全部');
}, { controls: { seed: 'many' } });

// ---------------------------------------------------------------------------
scenario('S05', '设置面板：五个分区、全部控件、校验、脏状态、LAN、窄屏', async (page) => {
  await goto(page);
  await openSettings(page);
  await shot(page, '80-settings-model', '设置 → 模型连接');
  await step(page, '供应商切换与草稿', async () => {
    await page.selectOption('#f-provider', 'openai');
    await settle(page, 200);
    await page.fill('#f-key', 'sk-test-123');
    await page.fill('#f-model', 'gpt-4o-mini');
    await shot(page, '81-provider-openai', '切到 OpenAI：默认端点、需要 Key');
    await page.selectOption('#f-provider', 'azure');
    await settle(page, 200);
    await shot(page, '82-provider-azure', '切到 Azure：无默认端点、标为必填');
    await page.selectOption('#f-provider', 'openai');
    await settle(page, 200);
    await shot(page, '83-provider-draft-restored', '切回 OpenAI：草稿恢复');
  });
  await step(page, '获取模型列表：成功 / 失败', async () => {
    await page.click('#btn-fetch-models');
    await page.waitForSelector('#f-model-chips:not(.hidden)');
    await shot(page, '84-model-chips', '模型列表 chips');
    await page.locator('#f-model-chips .chip').first().click();
    await page.fill('#f-url', 'https://api.openai.com/v1/fail');
    await page.click('#btn-fetch-models');
    await page.waitForFunction(() => (document.querySelector('#f-model-hint')?.textContent ?? '').includes('失败'));
    await shot(page, '85-models-failed', '获取失败：提示保留手填路径');
    await page.fill('#f-url', 'https://api.openai.com/v1');
  });
  await step(page, '校验：缺少模型 ID', async () => {
    await page.fill('#f-model', '');
    await page.click('#btn-save-settings');
    await settle(page, 200);
    await shot(page, '86-validation-model', '保存被拦：汇总错误 + 字段错误');
    await page.fill('#f-model', 'gpt-4o-mini');
  });
  await step(page, '练习分区与阈值校验', async () => {
    await page.click('.rail-item[data-section="practice"]');
    await shot(page, '87-settings-practice', '设置 → 练习：风格、达标线、自动放行线、次数、维度');
    await page.fill('#f-confirm', '95');
    await page.click('#btn-save-settings');
    await settle(page, 200);
    await shot(page, '88-validation-threshold', '达标线高于自动放行线：错误提示位置');
    await page.fill('#f-confirm', '80');
    await page.click('#f-persona [data-value="strict"]');
    await page.click('[data-stepper="f-max"][data-delta="-1"]');
    await shot(page, '89-settings-dirty', '有改动：未保存徽标 + 保存按钮可用');
  });
  await step(page, '取消 → 未保存拦截 → 继续编辑 → 丢弃', async () => {
    await page.click('#btn-cancel-settings');
    await shot(page, '90-unsaved-bar', '关闭被拦：底部确认条');
    await page.click('#btn-continue-settings');
    await settle(page, 200);
    const hidden = await page.evaluate(() => document.querySelector('#settings-unsaved').classList.contains('hidden'));
    if (!hidden) throw new Error('继续编辑后确认条仍可见');
    await page.click('#btn-cancel-settings');
    await page.click('#btn-discard-settings');
    await settle(page, 200);
    const closed = await page.evaluate(() => document.querySelector('#settings-mask').classList.contains('hidden'));
    if (!closed) throw new Error('丢弃后设置面板未关闭');
    await shot(page, '91-discarded-closed', '丢弃并关闭');
  });
  await step(page, '语音分区', async () => {
    await openSettings(page);
    await page.click('.rail-item[data-section="voice"]');
    await shot(page, '92-settings-voice', '设置 → 语音');
    await page.locator('#settings-panel label.switch').nth(0).click();
    await page.locator('#settings-panel label.switch').nth(1).click();
    await page.selectOption('#f-tts-engine', 'edge');
    await page.selectOption('#f-asr-engine', 'http');
    await page.selectOption('#f-asr-lang', 'en-GB');
    await shot(page, '93-voice-toggled', '关闭朗读与语音输入');
  });
  await step(page, '外观分区：角色与成长', async () => {
    await page.click('.rail-item[data-section="appearance"]');
    await shot(page, '94-settings-appearance', '设置 → 外观：主题、语言、角色、成长、家族');
    await page.locator('#settings-role-picker .role-btn').nth(3).click();
    await settle(page, 300);
    await shot(page, '95-appearance-role-dad', '换成爸爸');
  });
  await step(page, '保存：语音入口应隐藏', async () => {
    await page.click('#btn-save-settings');
    await page.waitForSelector('#settings-mask.hidden', { state: 'attached' });
    await settle(page, 300);
    await shot(page, '96-saved-voice-off', '保存后：朗读按钮与麦克风隐藏，顶栏换成爸爸');
    const micHidden = await page.evaluate(() => document.querySelector('#btn-mic').classList.contains('hidden'));
    const speakHidden = await page.evaluate(() => document.querySelector('#btn-speak').classList.contains('hidden'));
    if (!micHidden || !speakHidden) throw new Error(`语音入口未隐藏 mic=${micHidden} speak=${speakHidden}`);
  });
  await step(page, '同步分区：LAN 开 / 复制 / 关', async () => {
    await openSettings(page);
    await page.click('.rail-item[data-section="sync"]');
    await shot(page, '97-settings-sync-off', '设置 → 同步：未开启');
    await page.click('#btn-lan-start');
    await settle(page, 300);
    await shot(page, '98-lan-on', '开启后：地址、配对码、按钮状态');
    await page.click('#btn-lan-copy');
    await settle(page, 200);
    await shot(page, '99-lan-copied', '复制地址');
    await page.click('#btn-lan-stop');
    await settle(page, 300);
    await shot(page, '100-lan-off', '关闭后');
    // 这一步改过设置，关闭会走脏状态拦截：确认条要显式丢弃，
    // 否则面板还开着，后面每一步都点不到被遮罩挡住的按钮。
    await page.click('#btn-cancel-settings');
    await settle(page, 200);
    await discardIfDirty(page);
  });
  await step(page, '保存失败', async () => {
    await page.evaluate(() => { window.__opensayMock.controls.failSave = true; });
    await openSettings(page);
    // 温度步进器在「模型连接」分区：先切过去再点。
    await page.click('.rail-item[data-section="model"]');
    await settle(page, 200);
    await page.click('[data-stepper="f-temp"][data-delta="1"]');
    await page.click('#btn-save-settings');
    await page.waitForSelector('#f-error:not(.hidden)');
    await shot(page, '101-save-failed', '保存失败：汇总错误');
    await page.evaluate(() => { window.__opensayMock.controls.failSave = false; });
    await page.click('#btn-cancel-settings');
    await page.click('#btn-discard-settings');
  });
  await step(page, 'Tab 焦点陷阱', async () => {
    await openSettings(page);
    let inside = true;
    for (let i = 0; i < 40; i += 1) {
      await page.keyboard.press('Tab');
      const ok = await page.evaluate(() => !!document.activeElement?.closest('#settings-panel'));
      if (!ok) { inside = false; break; }
    }
    if (!inside) throw new Error('Tab 跑出了设置面板');
    await page.keyboard.press('Escape');
  });
  await step(page, '点遮罩（有改动）也走脏状态拦截', async () => {
    await openSettings(page);
    await page.click('[data-stepper="f-temp"][data-delta="1"]');
    await page.mouse.click(60, 450);
    await settle(page, 200);
    const bar = await page.evaluate(() => !document.querySelector('#settings-unsaved').classList.contains('hidden'));
    if (!bar) throw new Error('点遮罩没有出现未保存确认条');
    await page.click('#btn-discard-settings');
  });
  await step(page, '窄屏设置 720×560 / 900×700', async () => {
    await page.setViewportSize({ width: 720, height: 560 });
    await openSettings(page);
    await shot(page, '102-settings-narrow-720', '最小窗口下的设置');
    await page.click('.rail-item[data-section="appearance"]');
    await shot(page, '103-settings-narrow-appearance', '最小窗口：外观分区');
    await page.click('#btn-cancel-settings');
    await page.setViewportSize({ width: 900, height: 700 });
    await openSettings(page);
    await shot(page, '104-settings-900', '900×700 设置');
    await page.click('#btn-cancel-settings');
    await page.setViewportSize({ width: 1440, height: 900 });
  });
}, { controls: { seed: 'rich' } });

// ---------------------------------------------------------------------------
scenario('S06', '词典：查词、生词本、选中即查', async (page) => {
  await goto(page);
  await step(page, '打开词典', async () => {
    await page.click('#btn-dict');
    await page.waitForSelector('#dict-panel:not(.hidden)');
    await shot(page, '110-dict-open', '词典面板：空态提示');
  });
  await step(page, '查词 / 收藏 / 清空 / 失败', async () => {
    await page.fill('#dict-input', 'picnic');
    await page.press('#dict-input', 'Enter');
    await page.waitForSelector('.dict-card');
    await shot(page, '111-dict-result', '词条：音标、释义、例句、用法');
    await page.click('.dict-card-actions .act-btn:nth-child(2)');
    await settle(page, 200);
    await shot(page, '112-dict-saved', '加入生词本');
    await page.click('#btn-dict-clear');
    await settle(page, 200);
    await shot(page, '113-dict-cleared', '清空生词本');
    await page.fill('#dict-input', 'fail');
    await page.press('#dict-input', 'Enter');
    await page.waitForSelector('.dict-error');
    await shot(page, '114-dict-error', '查词失败');
  });
  await step(page, '选中即查', async () => {
    await page.locator('.session-row', { hasText: 'Describe your weekend' }).first().locator('.session-main').click();
    await settle(page, 900);
    const sel = await page.evaluate(() => {
      // 选最后一条可见的老师气泡里的一个词
      const bubbles = Array.from(document.querySelectorAll('.msg-coach .bubble')).filter((b) => b.getBoundingClientRect().top > 120);
      const bubble = bubbles[bubbles.length - 1];
      const walker = document.createTreeWalker(bubble, NodeFilter.SHOW_TEXT);
      let node;
      while ((node = walker.nextNode())) {
        const m = /[A-Za-z]{5,}/.exec(node.textContent);
        if (m) {
          const i = m.index;
          const range = document.createRange();
          range.setStart(node, i);
          range.setEnd(node, i + m[0].length);
          const selection = window.getSelection();
          selection.removeAllRanges();
          selection.addRange(range);
          bubble.dispatchEvent(new MouseEvent('mouseup', { bubbles: true }));
          return true;
        }
      }
      return false;
    });
    if (!sel) throw new Error('没找到可选中的词');
    await page.waitForSelector('#dict-popover:not(.hidden)');
    await shot(page, '115-selection-popover', '选中单词后浮出「查这个词」');
    await page.click('#dict-popover .dict-popover-btn');
    await page.waitForSelector('.dict-card');
    await shot(page, '116-dict-from-selection', '点击后查出词条');
    await page.click('#btn-dict-close');
    await shot(page, '117-dict-closed', '收起词典');
  });
}, { controls: { seed: 'rich' } });

// ---------------------------------------------------------------------------
scenario('S07', '洞察：空态、加载失败、从错题跳回会话', async (page) => {
  await goto(page);
  await page.click('#tab-insights');
  await page.waitForSelector('#insights-panel-mistakes:not(.hidden)');
  await settle(page, 400);
  await shot(page, '120-mistakes-empty', '错题空态');
  await page.click('#insights-tab-progress');
  await settle(page, 400);
  await shot(page, '121-progress-empty', '进步空态');
  await page.click('#insights-tab-assessment');
  await settle(page, 500);
  await shot(page, '122-assessment-failed', '评估失败：无练习记录');
  await page.click('.assessment-refresh');
  await settle(page, 300);
  await page.evaluate(() => { window.__opensayMock.controls.failProgress = true; });
  await page.click('#insights-tab-progress');
  await settle(page, 400);
  await shot(page, '123-progress-failed', '进步数据加载失败');
  await page.evaluate(() => { window.__opensayMock.controls.failProgress = false; });
}, { controls: { seed: 'none' } });

scenario('S07b', '洞察：点错题行跳回会话', async (page) => {
  await goto(page);
  await page.click('#tab-insights');
  await settle(page, 500);
  await shot(page, '125-mistakes-list', '错题列表（含已订正轮次）');
  await page.click('.mistake-row');
  await settle(page, 900);
  await shot(page, '124-mistake-opens-session', '点错题行：跳回会话并提示来源');
}, { controls: { seed: 'rich' } });

// ---------------------------------------------------------------------------
scenario('S08', '内容边界：启动警告、超长话题与回答、中文与 emoji、处理中、窄屏、英文、深色', async (page) => {
  await goto(page);
  await step(page, '启动警告条', async () => {
    await page.evaluate(() => {
      sessionStorage.setItem('__opensay_controls', JSON.stringify({ warnings: ['数据库 /Users/kou/Library/Application Support/opensay/coach.db 打开失败：disk I/O error。本次练习只保存在内存中，退出后不会保留。', '配置文件含未知字段，已忽略。'] }));
    });
    await page.reload({ waitUntil: 'load' });
    await page.waitForSelector('#startup-banner:not(.hidden)');
    await shot(page, '130-startup-banner', '启动降级警告条');
    await page.evaluate(() => { sessionStorage.removeItem('__opensay_controls'); });
    await page.reload({ waitUntil: 'load' });
    await page.waitForSelector('#btn-new');
  });
  await step(page, '超长话题', async () => {
    const topic = 'Describe a memorable trip you took with your family when you were a child, and explain why that particular journey still matters to you today and how it changed the way you think about travel';
    await type(page, topic);
    await enter(page);
    await page.waitForSelector('.msg-coach .bubble:not(.typing)');
    await settle(page, 300);
    await shot(page, '131-long-topic', '超长话题：顶栏、目标栏、侧栏行');
  });
  await step(page, '超长回答 + 无空格长串', async () => {
    const long = `${'I think the most memorable trip was the one we took to the seaside when I was about ten years old, because it was the first time I saw the ocean and my father taught me how to swim in the waves. '.repeat(6)}${'supercalifragilisticexpialidocious'.repeat(8)}`;
    await page.evaluate(() => { window.__opensayMock.controls.nextTotals = [79]; });
    await type(page, long);
    await enter(page);
    await waitScore(page, 1);
    await shot(page, '132-long-answer', '超长回答：气泡换行、长串不撑破布局');
    await page.click('.answer-score .score-pill');
    await shot(page, '133-long-answer-score', '展开评分');
  });
  await step(page, '中文与 emoji 回答', async () => {
    await page.evaluate(() => { window.__opensayMock.controls.nextTotals = [81]; });
    await type(page, '我今天很开心 😄 because I went to the park 🌳 with my family 👨‍👩‍👧 and we had a great time!!!');
    await enter(page);
    await waitScore(page, 2);
    await shot(page, '134-cjk-emoji-answer', '中文 + emoji 回答');
  });
  await step(page, '处理中状态', async () => {
    await page.evaluate(() => { window.__opensayMock.controls.scoreDelay = 2500; window.__opensayMock.controls.nextTotals = [84]; });
    await type(page, 'This answer is being scored right now.');
    await enter(page);
    await page.waitForSelector('#state-pill.busy');
    await shot(page, '135-busy-processing', '评分中：状态 pill「处理中」、输入框禁用、发送禁用');
    await page.evaluate(() => { window.__opensayMock.controls.scoreDelay = 0; });
    await waitScore(page, 3);
  });
  await step(page, '窄屏 720×560：会话 / 轨迹 / 洞察 / 词典', async () => {
    await page.setViewportSize({ width: 720, height: 560 });
    await settle(page, 300);
    await shot(page, '136-narrow-session', '最小窗口：对话');
    await page.click('#tab-timeline');
    await shot(page, '137-narrow-timeline', '最小窗口：轨迹');
    await page.click('#tab-insights');
    await settle(page, 400);
    await shot(page, '138-narrow-insights', '最小窗口：洞察');
    // 查词按钮属于输入区工具条，输入区只在对话视图出现。
    await page.click('#tab-chat');
    await page.click('#btn-dict');
    await shot(page, '139-narrow-dict', '最小窗口：词典');
    await page.click('#btn-dict-close');
    await page.click('#tab-chat');
    await page.setViewportSize({ width: 1440, height: 900 });
  });
  await step(page, '英文界面：会话 / 轨迹 / 洞察 / 设置', async () => {
    await openSettings(page);
    await page.click('.rail-item[data-section="appearance"]');
    await page.click('#f-ui-lang [data-value="en"]');
    await page.click('#btn-cancel-settings');
    await shot(page, '140-en-session', '英文：对话');
    await page.click('#tab-timeline');
    await shot(page, '141-en-timeline', '英文：轨迹');
    await page.click('#tab-insights');
    await settle(page, 400);
    await shot(page, '142-en-insights', '英文：洞察');
    await openSettings(page);
    await page.click('.rail-item[data-section="practice"]');
    await shot(page, '143-en-settings-practice', '英文：设置 → 练习');
    await page.click('.rail-item[data-section="voice"]');
    await shot(page, '144-en-settings-voice', '英文：设置 → 语音');
    await page.click('.rail-item[data-section="sync"]');
    await shot(page, '145-en-settings-sync', '英文：设置 → 同步');
    await page.click('#btn-cancel-settings');
  });
  await step(page, '深色主题：会话 / 轨迹 / 洞察 / 设置 / 词典', async () => {
    await openSettings(page);
    await page.click('.rail-item[data-section="appearance"]');
    await page.click('#f-theme [data-value="dark"]');
    await shot(page, '150-dark-settings', '深色：设置 → 外观');
    await page.click('#btn-cancel-settings');
    await page.click('#tab-chat');
    await shot(page, '151-dark-session', '深色：对话');
    await page.click('#tab-timeline');
    await shot(page, '152-dark-timeline', '深色：轨迹');
    await page.click('#tab-insights');
    await page.click('#insights-tab-progress');
    await settle(page, 400);
    await shot(page, '153-dark-insights', '深色：洞察 → 进步');
    // 查词按钮属于输入区工具条，输入区只在对话视图出现。
    await page.click('#tab-chat');
    await page.click('#btn-dict');
    await shot(page, '154-dark-dict', '深色：词典');
    await page.click('#btn-dict-close');
  });
}, { controls: { seed: 'rich' } });

// ---------------------------------------------------------------------------
const browser = await launch();
try {
  for (const s of scenarios.filter(pick)) {
    const page = await newPage(browser, s.opts);
    const started = Date.now();
    const before = results.steps.length;
    try {
      await s.fn(page);
    } catch (e) {
      results.scenarios.push({ id: s.id, title: s.title, fatal: String(e?.stack ?? e) });
      await shot(page, `FATAL-${s.id}`, '场景级崩溃');
      continue;
    } finally {
      results.scenarios.push({
        id: s.id,
        title: s.title,
        ms: Date.now() - started,
        stepsOk: results.steps.slice(before).filter((x) => x.ok).length,
        stepsFail: results.steps.slice(before).filter((x) => !x.ok).length,
        dialogs: page.__log.dialogs,
        downloads: page.__log.downloads,
      });
      await page.context().close();
    }
  }
} finally {
  save();
  await browser.close();
}
const fails = results.steps.filter((s) => !s.ok);
console.log(`shots=${results.shots.length} steps=${results.steps.length} failed=${fails.length}`);
for (const f of fails) console.log('FAIL', f.label, '→', f.error);
for (const sc of results.scenarios) if (sc.fatal) console.log('FATAL', sc.id, sc.fatal.split('\n')[0]);
