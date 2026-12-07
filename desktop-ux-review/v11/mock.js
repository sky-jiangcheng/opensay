/* OpenSay 桌面端 IPC mock：在浏览器里复刻 Rust 命令语义，供 Playwright 全界面巡检使用。
 * 只做「像后端一样回应」，不含评分质量；分数走向由 window.__opensayMock.controls 控制。 */
(() => {
  const overrides = window.__OPENSAY_MOCK_CONTROLS ?? {};
  const controls = Object.assign({
    /** 下一次评分的总分队列；用尽后用 defaultTotal。 */
    nextTotals: [],
    defaultTotal: 72,
    /** score_answer 直接抛错（可重试）。 */
    failScore: false,
    failScoreOnce: false,
    /** coach_feedback_message 抛错。 */
    failFeedback: false,
    /** coach_hint 返回空。 */
    emptyHint: false,
    /** assess_level 抛「还没有可评估的练习记录」。 */
    assessEmpty: false,
    /** analyze_session 抛错。 */
    failReview: false,
    /** define_word 抛错。 */
    failDefine: false,
    /** list_models 抛错。 */
    failModels: false,
    /** chat_stream 抛错。 */
    failChat: false,
    /** chat_stream 分片延迟（毫秒）。 */
    chatDelay: 25,
    /** score_answer 人工延迟（毫秒），用来截「处理中」状态。 */
    scoreDelay: 0,
    /** get_config 抛错。 */
    failConfig: false,
    /** list_sessions 抛错。 */
    failSessions: false,
    /** restore_session 抛错。 */
    failRestore: false,
    /** progress_overview 抛错。 */
    failProgress: false,
    /** startup_warnings 内容。 */
    warnings: [],
    /** save_settings 抛错。 */
    failSave: false,
    /** 预置数据：sessions / progress scores。 */
    seed: 'rich',
    /** 评分时每个维度的评语开关。 */
    dimComments: true,
  }, overrides);
  window.__opensayMock = { controls, calls: [], state: null };

  const calls = window.__opensayMock.calls;
  const now = () => Date.now();
  let seq = 1000;
  const uid = (p) => `${p}_${++seq}`;
  const DAY = 86400000;
  const HOUR = 3600000;

  // ------------------------------------------------------------------ 配置
  const config = {
    version: '1.0.0',
    app: { name: '开口 OpenSay', persona: 'encouraging', language: 'en', role: null },
    model: {
      source: 'remote',
      provider: 'deepseek',
      base_url: 'https://api.deepseek.com/v1',
      model_id: 'deepseek-chat',
      api_key: 'enc:v1:fake',
      temperature: 0.3,
      max_tokens: 1024,
      timeout_secs: 60,
      chat: null,
    },
    tts: { engine: 'browser', enabled: true, voice: null, rate: 1, pitch: 1 },
    asr: { engine: 'browser', enabled: true, language: null, base_url: null, model_id: null, api_key: null },
    correction: {
      persona: 'encouraging',
      rubric: {
        dimensions: [
          { name: '语法', weight: 0.3 },
          { name: '用词地道性', weight: 0.3 },
          { name: '句式多样性', weight: 0.2 },
          { name: '连贯性', weight: 0.2 },
        ],
      },
      thresholds: { confirm_score: 85, auto_pass_score: 90, max_attempts: 3 },
    },
    persistence: { db_path: '~/Library/Application Support/opensay/coach.db', history_limit: 200 },
  };
  const clone = (v) => JSON.parse(JSON.stringify(v));
  const thresholds = () => config.correction.thresholds;

  // ------------------------------------------------------------------ 存储
  /** sessions: Session[]；turns/messages/scores 以 session id 分桶。 */
  const db = { sessions: [], turns: new Map(), messages: new Map(), scores: new Map() };
  const bucket = (map, id) => {
    if (!map.has(id)) map.set(id, []);
    return map.get(id);
  };

  function makeSession(topic, at, opts = {}) {
    const s = {
      id: uid('sess'),
      topic,
      config_version: '1.0.0',
      started_at: at,
      pinned: !!opts.pinned,
      role: opts.role ?? null,
      mode: opts.mode ?? 'coach',
      last_score: null,
    };
    db.sessions.push(s);
    bucket(db.turns, s.id);
    bucket(db.messages, s.id);
    bucket(db.scores, s.id);
    return s;
  }

  function addTurn(s, ordinal, prompt, state, attempts, at) {
    const t = { id: uid('turn'), session_id: s.id, ordinal, prompt, state, attempts, created_at: at };
    bucket(db.turns, s.id).push(t);
    return t;
  }
  function addMessage(s, turn, role, content, at) {
    bucket(db.messages, s.id).push({ id: uid('msg'), turn_id: turn.id, role, content, created_at: at });
  }
  function addScore(s, turn, attempt, total, verdict, at) {
    const report = makeReport(total);
    // 真后端在会话上带「最后一次打分」，列表里能直接看见这段练得怎么样。
    s.last_score = total;
    bucket(db.scores, s.id).push({
      id: uid('score'),
      turn_id: turn.id,
      attempt,
      total,
      verdict,
      dimensions: report.dimensions,
      model_id: config.model.model_id,
      created_at: at,
      upgrade: report.upgrade,
      alternatives: report.alternatives,
    });
  }

  /** 一段已经练过的陪练会话：两轮，第一轮 72→88，第二轮 91。 */
  function seedCoachSession(topic, at, opts = {}) {
    const s = makeSession(topic, at, opts);
    let t = addTurn(s, 1, topic, 'turn_complete', 2, at);
    addMessage(s, t, 'assistant', `Hi, I'm Grey. Let's work on "${topic}" today. Tell me in English and I'll help you polish it as we go.`, at + 1000);
    addMessage(s, t, 'user', 'Last weekend I go to the park with my family and we have a picnic.', at + 60000);
    addScore(s, t, 1, 72, 'needs_correction', at + 61000);
    addMessage(s, t, 'hint', '上一句里 “Last weekend I go” 应该用过去式 “went”。先说去了哪儿，再说做了什么，两句更清楚。', at + 62000);
    addMessage(s, t, 'user', 'Last weekend I went to the park with my family and we had a picnic there.', at + 120000);
    addScore(s, t, 2, 88, 'confirmed', at + 121000);
    addMessage(s, t, 'assistant', 'Much better — the past tense is right now. Nice work. What did you eat at the picnic?', at + 122000);
    t = addTurn(s, 2, 'What did you eat at the picnic?', 'turn_complete', 1, at + 123000);
    addMessage(s, t, 'user', 'We ate sandwiches and my mum made some lemonade. It was delicious.', at + 180000);
    addScore(s, t, 1, 91, 'auto_passed', at + 181000);
    addMessage(s, t, 'hint', '这一句很自然。“It was delicious” 这种短句点评很地道，可以多用。', at + 182000);
    addMessage(s, t, 'assistant', 'That sounds lovely! Did you make the lemonade yourself, or is it a family recipe?', at + 183000);
    addTurn(s, 3, 'Did you make the lemonade yourself, or is it a family recipe?', 'idle', 0, at + 184000);
    return s;
  }

  function seedFreeSession(topic, at) {
    const s = makeSession(topic, at, { mode: 'free' });
    const t = addTurn(s, 1, topic, 'idle', 0, at);
    addMessage(s, t, 'user', 'Hi! I just watched a really good movie last night.', at + 1000);
    addMessage(s, t, 'assistant', 'Oh? Which one? I need something to watch this weekend.', at + 2000);
    addMessage(s, t, 'user', 'It was an animation about a little girl who can talk to animals.', at + 3000);
    addMessage(s, t, 'assistant', "That sounds adorable. Was it funny or more like a tear-jerker?", at + 4000);
    return s;
  }

  const progressScores = [];
  function seedProgress() {
    const base = now() - 6 * DAY;
    const totals = [64, 70, 58, 66, 72, 61, 75, 69, 78, 71, 80, 74, 83, 77, 86, 81, 88, 84, 90, 87, 92, 89];
    totals.forEach((total, i) => {
      const at = base + Math.floor(i / 4) * DAY + (i % 4) * HOUR;
      const verdict = total >= 90 ? 'auto_passed' : total >= 85 ? 'confirmed' : 'needs_correction';
      progressScores.push({ at, total, verdict, dimensions: makeReport(total).dimensions });
    });
  }

  function seedRich() {
    seedProgress();
    const t0 = now();
    // 真后端会把「这段跟谁练的」记在会话上，列表里要能看见。
    seedCoachSession('Describe your weekend', t0 - 10 * 60000, { role: 'classmate' });
    seedCoachSession('Introduce yourself and say which subject you like best', t0 - 3 * DAY, { role: 'teacher' });
    seedFreeSession('自由对话', t0 - DAY - 2 * HOUR);
    seedCoachSession('Talk about a mistake you made and what you learned from it', t0 - 5 * DAY, { pinned: true });
    const s = makeSession(
      'Describe a trip you would like to take with your family and explain why the destination matters to you',
      t0 - 12 * DAY,
      { role: 'dad' },
    );
    const t = addTurn(s, 1, s.topic, 'needs_correction', 1, t0 - 12 * DAY);
    addMessage(s, t, 'assistant', `Hi, I'm Grey. Let's work on "${s.topic}" today. Tell me in English and I'll help you polish it as we go.`, t0 - 12 * DAY + 1000);
    addMessage(s, t, 'user', 'I want go to Japan because I like anime very much and the food is good.', t0 - 12 * DAY + 2000);
    addScore(s, t, 1, 58, 'needs_correction', t0 - 12 * DAY + 3000);
    const empty = makeSession('Write an email to your teacher asking for a day off', t0 - 40 * DAY);
    addTurn(empty, 1, empty.topic, 'idle', 0, t0 - 40 * DAY);
  }

  function seedEmpty() {
    seedProgress();
  }

  function seedMany() {
    seedRich();
    const t0 = now();
    for (let i = 0; i < 55; i += 1) {
      makeSession(`Practice topic number ${i + 1} for load-more testing`, t0 - (i + 1) * HOUR);
    }
  }

  // ------------------------------------------------------------------ 评分
  function makeReport(total) {
    const clamp = (n) => Math.max(0, Math.min(100, Math.round(n)));
    const dims = config.correction.rubric.dimensions;
    const offsets = [4, -2, 1, -6];
    const names = config.correction.rubric.dimensions.map((d) => d.name);
    const comments = {
      语法: '时态要统一：讲过去的事用过去式，别在中途切回现在时。',
      用词地道性: '“very good” 可以换成 more natural 的说法，比如 “delicious” 或 “lovely”。',
      句式多样性: '三句话都是 “主语 + 动词” 开头，试试用 “Last weekend,” 或 “What I loved most was…” 起句。',
      连贯性: '句子之间缺一个连接，加一个 “and then” 或 “after that” 会更顺。',
    };
    const dimensions = dims.map((d, i) => ({
      name: d.name,
      score: clamp(total + offsets[i]),
      weight: d.weight,
      comment: controls.dimComments ? comments[d.name] : null,
    }));
    return {
      dimensions,
      total: clamp(total),
      comments: [
        '整体意思清楚，但有几处时态和用词可以更自然。',
        '下一句试着先给结论，再补一个细节，听起来更像母语者。',
      ],
      upgrade: 'Last weekend, my family and I went to the park for a picnic — it was such a lovely afternoon.',
      alternatives: [
        'We had a picnic in the park last weekend with my family.',
        'Last weekend saw us heading to the park for a family picnic.',
      ],
    };
  }

  function verdictFor(total) {
    const th = thresholds();
    if (total >= th.auto_pass_score) return 'auto_passed';
    if (total >= th.confirm_score) return 'confirmed';
    return 'needs_correction';
  }

  // ------------------------------------------------------------------ 状态机
  const machine = {
    state: 'idle',
    attempts: 0,
    last: null,
    history: [],
    seq: 0,
    sessionId: null,
    turnId: null,
    ordinal: 0,
    prompt: '',
  };

  function snap() {
    return {
      state: machine.state,
      round: machine.turnId ? Math.max(machine.ordinal, 1) : machine.ordinal + 1,
      prompt: machine.prompt,
      attempts: machine.attempts,
      max_attempts: thresholds().max_attempts,
      attempts_remaining: Math.max(0, thresholds().max_attempts - machine.attempts),
      last_report: machine.last ? clone(machine.last) : null,
      history: clone(machine.history),
    };
  }

  function transition(action, to, total, verdict, note) {
    machine.seq += 1;
    machine.history.push({
      seq: machine.seq,
      from: machine.state,
      action,
      to,
      attempts: machine.attempts,
      total: total ?? null,
      verdict: verdict ?? null,
      note,
    });
    machine.state = to;
  }

  function submit() {
    if (machine.state === 'idle') {
      machine.attempts = 1;
      machine.last = null;
      transition('submit_answer', 'awaiting_score', null, null, '首次提交，等待打分');
    } else if (machine.state === 'needs_correction') {
      machine.attempts += 1;
      transition('submit_answer', 'awaiting_score', null, null, `第 ${machine.attempts} 次提交，等待重新打分`);
    } else {
      throw { code: 'internal', message: `非法状态转移：当前 ${machine.state} 不接受动作 SubmitAnswer`, retryable: false };
    }
    return snap();
  }

  function cancelSubmit() {
    if (machine.state !== 'awaiting_score') {
      throw { code: 'internal', message: '非法状态转移：当前状态不接受撤销提交', retryable: false };
    }
    const t = machine.history.pop();
    if (t) {
      machine.state = t.from;
      machine.attempts = Math.max(0, machine.attempts - 1);
      machine.seq = Math.max(0, machine.seq - 1);
    } else {
      machine.state = 'idle';
      machine.attempts = 0;
    }
    return snap();
  }

  function applyScore(report, topic, answer) {
    if (machine.state !== 'awaiting_score') {
      throw { code: 'internal', message: '非法状态转移：当前状态不接受打分', retryable: false };
    }
    const th = thresholds();
    const verdict = verdictFor(report.total);
    machine.last = clone(report);
    const pass = verdict !== 'needs_correction';
    const released = !pass && machine.attempts >= th.max_attempts;
    const to = pass || released ? 'turn_complete' : 'needs_correction';
    const note = pass
      ? verdict === 'auto_passed'
        ? '达到自动放行线，直接完成'
        : '达到确认线，本轮完成'
      : released
        ? '达到最大修改次数，按最佳努力放行'
        : `未达标，剩余 ${th.max_attempts - machine.attempts} 次修改机会`;
    transition('apply_score', to, report.total, verdict, note);

    // 落库：会话 / 轮次 / 用户消息 / 评分
    let session = db.sessions.find((s) => s.id === machine.sessionId);
    if (!session) {
      session = makeSession(topic, now(), { role: config.app.role, mode: 'coach' });
      machine.sessionId = session.id;
    }
    let turn = bucket(db.turns, session.id).find((t) => t.id === machine.turnId);
    if (!turn) {
      turn = addTurn(session, machine.ordinal + 1, topic, 'awaiting_score', machine.attempts, now());
      machine.turnId = turn.id;
      machine.ordinal = turn.ordinal;
      machine.prompt = topic;
    }
    bucket(db.messages, session.id).push({ id: uid('msg'), turn_id: turn.id, role: 'user', content: answer, created_at: now() });
    bucket(db.scores, session.id).push({
      id: uid('score'),
      turn_id: turn.id,
      attempt: machine.attempts,
      total: report.total,
      verdict,
      dimensions: clone(report.dimensions),
      model_id: config.model.model_id,
      created_at: now(),
      upgrade: report.upgrade,
      alternatives: report.alternatives,
    });
    turn.state = machine.state;
    turn.attempts = machine.attempts;
    progressScores.push({ at: now(), total: report.total, verdict, dimensions: clone(report.dimensions) });
    return snap();
  }

  function nextTurn(prompt) {
    if (machine.state !== 'turn_complete') {
      throw { code: 'internal', message: '非法状态转移：当前状态不接受进入下一轮', retryable: false };
    }
    const p = (prompt ?? '').trim();
    transition('next_turn', 'idle', null, null, '进入下一轮');
    machine.attempts = 0;
    machine.last = null;
    const session = db.sessions.find((s) => s.id === machine.sessionId);
    if (session) {
      const turn = addTurn(session, machine.ordinal + 1, p, 'idle', 0, now());
      machine.turnId = turn.id;
      machine.ordinal = turn.ordinal;
    } else {
      machine.turnId = null;
    }
    machine.prompt = p;
    return snap();
  }

  function resetPractice() {
    const from = machine.state;
    machine.state = 'idle';
    machine.attempts = 0;
    machine.last = null;
    machine.seq += 1;
    machine.history.push({ seq: machine.seq, from, action: 'reset', to: 'idle', attempts: 0, total: null, verdict: null, note: '重置' });
    const turn = machine.turnId && bucket(db.turns, machine.sessionId).find((t) => t.id === machine.turnId);
    if (turn) {
      turn.state = 'idle';
      turn.attempts = 0;
    }
    return snap();
  }

  function rebuildHistory(sessionId) {
    const turns = bucket(db.turns, sessionId);
    if (turns.length === 0) return [];
    const scores = bucket(db.scores, sessionId);
    const out = [];
    let seqNo = 0;
    let from = 'idle';
    seqNo += 1;
    out.push({ seq: seqNo, from: 'idle', action: 'reset', to: 'idle', attempts: 0, total: null, verdict: null, note: `开始会话：${turns[0].prompt}` });
    for (let i = 0; i < turns.length; i += 1) {
      const turn = turns[i];
      const ts = scores.filter((s) => s.turn_id === turn.id);
      for (const score of ts) {
        seqNo += 1;
        out.push({ seq: seqNo, from, action: 'submit_answer', to: 'awaiting_score', attempts: score.attempt, total: null, verdict: null, note: `提交第 ${score.attempt} 次回答` });
        const pass = score.verdict !== 'needs_correction';
        const released = !pass && score.attempt >= thresholds().max_attempts;
        const to = pass || released ? 'turn_complete' : 'needs_correction';
        seqNo += 1;
        out.push({
          seq: seqNo,
          from: 'awaiting_score',
          action: 'apply_score',
          to,
          attempts: score.attempt,
          total: score.total,
          verdict: score.verdict,
          note: released ? '达到最大修改次数，按最佳努力放行' : `模型打分 ${score.total}`,
        });
        from = to;
      }
      if (i + 1 < turns.length && ts.length > 0) {
        seqNo += 1;
        out.push({ seq: seqNo, from, action: 'next_turn', to: 'idle', attempts: 0, total: null, verdict: null, note: '进入下一轮' });
        from = 'idle';
      }
    }
    return out;
  }

  function restore(sessionId) {
    const session = db.sessions.find((s) => s.id === sessionId);
    if (!session) throw { code: 'storage', message: `会话不存在: ${sessionId}`, retryable: false };
    let turns = bucket(db.turns, sessionId).slice();
    if (turns.length && turns[turns.length - 1].state === 'turn_complete') {
      turns.push(addTurn(session, turns[turns.length - 1].ordinal + 1, session.topic, 'idle', 0, now()));
    }
    const turn = turns[turns.length - 1];
    const last = turn ? bucket(db.scores, sessionId).filter((s) => s.turn_id === turn.id).slice(-1)[0] : null;
    const state = turn ? (turn.state === 'awaiting_score' ? 'idle' : turn.state) : 'idle';
    const attempts = turn ? (turn.state === 'awaiting_score' ? 0 : turn.attempts) : 0;
    machine.state = state;
    machine.attempts = attempts;
    machine.last = last
      ? { dimensions: clone(last.dimensions), total: last.total, comments: [], upgrade: null, alternatives: [] }
      : null;
    machine.history = [];
    machine.seq = 0;
    machine.sessionId = sessionId;
    machine.turnId = turn ? turn.id : null;
    machine.ordinal = turn ? turn.ordinal : 0;
    machine.prompt = (turn && turn.prompt.trim()) || session.topic;
    const s = snap();
    s.history = rebuildHistory(sessionId);
    return s;
  }

  function startSession(topic, role, mode) {
    const session = makeSession(topic, now(), { role: role ?? config.app.role, mode: mode ?? 'coach' });
    machine.state = 'idle';
    machine.attempts = 0;
    machine.last = null;
    machine.history = [];
    machine.seq = 0;
    machine.sessionId = session.id;
    const turn = addTurn(session, 1, topic, 'idle', 0, now());
    machine.turnId = turn.id;
    machine.ordinal = 1;
    machine.prompt = topic;
    return clone(session);
  }

  // ------------------------------------------------------------------ 注册表
  const providers = [
    { id: 'ollama', display_name: 'Ollama（本地）', base_url: 'http://127.0.0.1:11434/v1', api_key_required: false, supports_streaming: true, note: '本地推理，无需鉴权；模型名需与 ollama list 一致' },
    { id: 'deepseek', display_name: 'DeepSeek', base_url: 'https://api.deepseek.com/v1', api_key_required: true, supports_streaming: true, note: '需要 API Key；打分建议固定低温度' },
    { id: 'openai', display_name: 'OpenAI', base_url: 'https://api.openai.com/v1', api_key_required: true, supports_streaming: true, note: '需要 API Key；接口与标准 OpenAI 完全一致' },
    { id: 'azure', display_name: 'Azure OpenAI', base_url: null, api_key_required: true, supports_streaming: true, note: '无统一默认端点，需填 deployment 路径' },
    { id: 'moonshot', display_name: 'Moonshot（Kimi）', base_url: 'https://api.moonshot.cn/v1', api_key_required: true, supports_streaming: true, note: '需要 API Key' },
    { id: 'zhipu', display_name: '智谱 GLM', base_url: 'https://open.bigmodel.cn/api/paas/v4', api_key_required: true, supports_streaming: true, note: '需要 API Key' },
    { id: 'dashscope', display_name: '百炼（Qwen）', base_url: 'https://dashscope.aliyuncs.com/compatible-mode/v1', api_key_required: true, supports_streaming: true, note: '需要 API Key；兼容模式走 OpenAI 协议' },
    { id: 'custom', display_name: '自定义（OpenAI 兼容）', base_url: null, api_key_required: false, supports_streaming: true, note: '任意 OpenAI 兼容服务，需自行填 base_url 与 model_id' },
  ];
  const roles = [
    { id: 'teacher', display_name: '格瑞老师', relation: '英语老师，严谨但护着你', topics: ['Introduce yourself and say which subject you like best', 'Describe a class you enjoyed and why', 'Talk about a mistake you made and what you learned from it', 'Write an email to your teacher asking for a day off', 'If you could study abroad for half a year, what would you do?'] },
    { id: 'classmate', display_name: '小卡', relation: '同桌，最爱和你八卦', topics: ['Describe your weekend in a fun way', 'Tell your seatmate what you want to do at break', 'Tell me the funniest thing that happened at school', 'Recommend an animation or a movie you love', 'If there is an exam tomorrow, how would you study tonight?'] },
    { id: 'mum', display_name: '妈妈', relation: '总在催你早睡的那个', topics: ['Describe your day to your mum', 'Tell your mum about the dish you cook best', 'Tell your mum about something that made you happy today', 'Talk with your mum about what you want to do this weekend', 'Describe your room and what you would change about it'] },
    { id: 'dad', display_name: '爸爸', relation: '带你运动、带你修东西的那个', topics: ['Tell your dad about your weekend', 'Talk about a sport or outdoor activity you like', 'Describe something you want to build or fix', 'Talk with your dad about a skill you want to learn', 'Describe a trip you would like to take with your family'] },
    { id: 'friend', display_name: '噗噜', relation: '养在窗台上的小鹦鹉', topics: ['Tell your bird friend about your day', 'Say hello to your bird and tell it about your mood', 'Describe the best thing that happened today', 'Tell your friend about your favorite color and why', 'Tell your friend what you want to do this weekend'] },
  ];
  const openings = {
    teacher: (t) => `Hi, I'm Grey. Let's work on "${t}" today. Tell me in English and I'll help you polish it as we go.`,
    classmate: (t) => `Yo! "${t}" — that's my thing. Just tell me about it in English, don't overthink it!`,
    mum: (t) => `Hi sweetie, let's talk about "${t}". Tell me about it in English, and don't forget to eat properly today.`,
    dad: (t) => `Hey, good to see you. So, "${t}" — tell me about it in English. I'm listening.`,
    friend: (t) => `Hi hi! "${t}"! Tell me, tell me — in English! What's it like?`,
  };

  // ------------------------------------------------------------------ 事件
  const callbacks = new Map();
  let cbSeq = 0;
  const eventListeners = new Map(); // event -> Set(ids)
  window.__opensayMock.emit = (event, payload) => {
    const ids = eventListeners.get(event) ?? [];
    for (const id of ids) {
      const cb = callbacks.get(id);
      if (cb) cb({ event, id, payload });
    }
  };

  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

  async function chatStream(history) {
    if (controls.failChat) throw { code: 'model', message: '连接模型失败：401 Unauthorized', retryable: true };
    const last = history[history.length - 1]?.content ?? '';
    const text = last.includes('weekend')
      ? "That sounds like a lovely weekend. A picnic in the park is such a simple pleasure, isn't it? What did you eat there?"
      : last.includes('movie')
        ? "I love animated films too — the ones about talking animals always get me. Was it funny or more like a tear-jerker?"
        : "Nice, that's a good start. Can you tell me a bit more about why it matters to you?";
    for (const piece of text.split(/(?<=[,.?!])\s/)) {
      await sleep(controls.chatDelay);
      window.__opensayMock.emit('opensay://token', `${piece} `);
    }
    return text;
  }

  // ------------------------------------------------------------------ 命令分发
  const S = (v) => JSON.parse(JSON.stringify(v));

  /**
   * 真 Tauri 会把前端的 camelCase 参数名转成 Rust 的 snake_case。
   * mock 得做同一件事，否则 save_settings 读到的 model_id 全是 undefined，
   * 界面就会显示「DeepSeek · undefined」这种假故障。
   * 这里两种写法都给上，handler 随便用哪个都拿得到。
   */
  function normalizeArgs(args) {
    const out = {};
    for (const [key, value] of Object.entries(args || {})) {
      out[key] = value;
      const snake = key.replace(/[A-Z]/g, (c) => '_' + c.toLowerCase());
      out[snake] = value;
    }
    return out;
  }

  async function invoke(cmd, rawArgs = {}) {
    const args = normalizeArgs(rawArgs);
    calls.push({ cmd, args });
    await sleep(15);
    switch (cmd) {
      case 'plugin:app|version':
        return '0.6.0';
      case 'plugin:event|unlisten':
        return null;
      case 'get_config':
        if (controls.failConfig) throw { code: 'internal', message: '读取配置失败：文件被占用', retryable: false };
        return S(config);
      case 'startup_warnings':
        return S(controls.warnings);
      case 'get_snapshot':
        return snap();
      case 'list_providers':
        return S(providers);
      case 'list_roles':
        return S(roles);
      case 'list_models': {
        if (controls.failModels || String(args.baseUrl ?? args.base_url ?? '').includes('fail')) {
          throw { code: 'model', message: '404 Not Found：该端点不支持 /models', retryable: false };
        }
        return ['deepseek-chat', 'deepseek-reasoner', 'deepseek-coder'];
      }
      case 'set_role': {
        config.app.role = args.role ?? null;
        return S(config);
      }
      case 'save_settings': {
        if (controls.failSave) throw { code: 'storage', message: '写入配置失败：磁盘只读', retryable: false };
        config.model.provider = args.provider;
        config.model.base_url = args.base_url || config.model.base_url;
        config.model.model_id = args.model_id;
        config.model.temperature = args.temperature ?? config.model.temperature;
        config.model.chat = args.chatModelId ? { model_id: args.chatModelId, temperature: args.chatTemperature ?? undefined } : null;
        config.app.persona = args.persona;
        config.correction.persona = args.persona;
        config.correction.thresholds = { confirm_score: args.confirmScore, auto_pass_score: args.autoPassScore, max_attempts: args.maxAttempts };
        config.app.role = args.role ?? null;
        config.tts.enabled = args.ttsEnabled;
        config.tts.engine = args.ttsEngine;
        config.asr.enabled = args.asrEnabled;
        config.asr.engine = args.asrEngine;
        config.asr.language = args.asrLanguage || null;
        return S(config);
      }
      case 'progress_overview': {
        if (controls.failProgress) throw { code: 'storage', message: '数据库被锁', retryable: true };
        const list = progressScores.slice(-(args.limit ?? 200));
        return { sessions: db.sessions.length, turns: db.sessions.reduce((n, s) => n + bucket(db.turns, s.id).length, 0), scores: S(list) };
      }
      case 'start_session':
        return startSession(String(args.topic), args.role, args.mode);
      case 'list_sessions':
      case 'search_sessions': {
        if (controls.failSessions) throw { code: 'storage', message: '数据库被锁', retryable: true };
        let list = db.sessions.slice();
        const q = String(args.query ?? '').trim().toLowerCase();
        if (cmd === 'search_sessions' && q) list = list.filter((s) => s.topic.toLowerCase().includes(q));
        const filter = String(args.filter ?? 'all');
        const th = thresholds().confirm_score;
        if (filter === 'pinned') list = list.filter((s) => s.pinned);
        else if (filter === 'low_score') {
          list = list.filter((s) => bucket(db.scores, s.id).some((sc) => sc.total < th));
        } else if (filter === 'recent') list = list.filter((s) => s.started_at >= now() - 7 * DAY);
        else if (filter === 'coach') list = list.filter((s) => s.mode !== 'free');
        else if (filter === 'free') list = list.filter((s) => s.mode === 'free');
        const sort = String(args.sort ?? 'recent');
        list.sort((a, b) => {
          if (a.pinned !== b.pinned) return a.pinned ? -1 : 1;
          if (sort === 'oldest') return a.started_at - b.started_at;
          if (sort === 'topic') return a.topic.localeCompare(b.topic);
          return b.started_at - a.started_at;
        });
        return S(list.slice(0, Number(args.limit ?? 50)));
      }
      case 'set_session_pinned': {
        const s = db.sessions.find((x) => x.id === args.sessionId);
        if (!s) throw { code: 'storage', message: '会话不存在', retryable: false };
        s.pinned = !!args.pinned;
        return S(s);
      }
      case 'rename_session': {
        const s = db.sessions.find((x) => x.id === args.sessionId);
        if (!s) throw { code: 'storage', message: '会话不存在', retryable: false };
        if (!String(args.topic).trim()) throw { code: 'internal', message: '话题不能为空', retryable: false };
        s.topic = String(args.topic).trim();
        return S(s);
      }
      case 'delete_session': {
        const i = db.sessions.findIndex((x) => x.id === args.sessionId);
        if (i < 0) throw { code: 'storage', message: '会话不存在', retryable: false };
        db.sessions.splice(i, 1);
        if (machine.sessionId === args.sessionId) {
          machine.sessionId = null;
          machine.turnId = null;
          machine.state = 'idle';
          machine.history = [];
          machine.ordinal = 0;
        }
        return null;
      }
      case 'export_session': {
        const s = db.sessions.find((x) => x.id === args.sessionId);
        if (!s) throw { code: 'storage', message: '会话不存在', retryable: false };
        const messages = bucket(db.messages, s.id);
        const content =
          args.format === 'json'
            ? JSON.stringify({ session: s, messages }, null, 2)
            : `# ${s.topic}\n\n` + messages.map((m) => `- **${m.role}**: ${m.content}`).join('\n');
        return { filename: `${s.topic.slice(0, 24).replace(/\s+/g, '-')}.${args.format === 'json' ? 'json' : 'md'}`, content };
      }
      case 'restore_session': {
        if (controls.failRestore) throw { code: 'storage', message: '数据库被锁', retryable: true };
        return restore(String(args.sessionId));
      }
      case 'get_session_history': {
        const id = String(args.sessionId);
        return S({ turns: bucket(db.turns, id), messages: bucket(db.messages, id), scores: bucket(db.scores, id) });
      }
      case 'get_session': {
        const s = db.sessions.find((x) => x.id === args.sessionId);
        if (!s) throw { code: 'storage', message: `会话不存在: ${args.sessionId}`, retryable: false };
        return S(s);
      }
      case 'list_mistakes': {
        // 与 Rust 一致：轮次里只要有一次低于阈值就算错题；score 是该轮最近一次打分。
        const below = Number(args.below ?? 85);
        const items = [];
        for (const s of db.sessions) {
          const turns = bucket(db.turns, s.id);
          const scores = bucket(db.scores, s.id);
          for (const t of turns) {
            const all = scores.filter((x) => x.turn_id === t.id);
            if (!all.some((x) => x.total < below)) continue;
            const sc = all.slice(-1)[0];
            items.push({ turn: S(t), score: sc ? S(sc) : null, lowest: S(all.reduce((a, b) => (b.total < a.total ? b : a))), topic: s.topic });
          }
        }
        items.sort((a, b) => b.turn.created_at - a.turn.created_at);
        return S(items.slice(0, Number(args.limit ?? 30)));
      }
      case 'submit_answer':
        return submit();
      case 'cancel_submit':
        return cancelSubmit();
      case 'record_message': {
        const s = db.sessions.find((x) => x.id === machine.sessionId);
        if (!s || !String(args.content).trim()) return null;
        let turn = bucket(db.turns, s.id).find((t) => t.id === machine.turnId);
        if (!turn) {
          turn = addTurn(s, machine.ordinal + 1, machine.prompt, 'idle', 0, now());
          machine.turnId = turn.id;
          machine.ordinal = turn.ordinal;
        }
        bucket(db.messages, s.id).push({ id: uid('msg'), turn_id: turn.id, role: String(args.role), content: String(args.content), created_at: now() });
        return null;
      }
      case 'next_turn':
        return nextTurn(args.prompt);
      case 'reset_practice':
        return resetPractice();
      case 'score_answer': {
        if (controls.scoreDelay) await sleep(controls.scoreDelay);
        if (controls.failScore || controls.failScoreOnce) {
          controls.failScoreOnce = false;
          throw { code: 'model', message: '模型请求失败：连接超时（60s）', retryable: true };
        }
        const total = controls.nextTotals.length ? controls.nextTotals.shift() : controls.defaultTotal;
        if (total === null) throw { code: 'model', message: '模型返回了无法解析的评分', retryable: true };
        const report = makeReport(total);
        return applyScore(report, String(args.topic), String(args.answer));
      }
      case 'coach_feedback_message':
        if (controls.failFeedback) throw { code: 'model', message: '生成反馈失败', retryable: true };
        return 'Nice — this round is complete. Your sentence is clear and the tense is consistent now. What did you enjoy most about it?';
      case 'coach_hint':
        return controls.emptyHint ? '' : '这一轮整体不错。下一句可以试着用 “What I enjoyed most was…” 开头，听起来更自然。';
      case 'chat_opening':
        return (openings[config.app.role ?? 'teacher'] ?? openings.teacher)(String(args.topic));
      case 'analyze_session': {
        if (controls.failReview) throw { code: 'model', message: '复盘失败：模型返回空内容', retryable: true };
        await sleep(300);
        return {
          summary: '整段对话意思清楚，时态基本正确；主要问题是句式单一，几处用词偏直译。',
          highlights: ['“we had a picnic there” 用得自然', '能主动补充细节（lemonade）'],
          issues: [
            { quote: 'Last weekend I go to the park', problem: '讲过去的周末要用过去式。', better: 'Last weekend I went to the park.' },
            { quote: 'the food is good', problem: '“good” 太笼统，口语里可以更具体。', better: 'The food was delicious.' },
          ],
          next_steps: ['每轮至少用一次连接词（and then / after that）', '把 “very + 形容词” 换成更具体的形容词'],
          recommended_topics: ['Describe a meal you had outdoors', 'Talk about a family tradition'],
        };
      }
      case 'assess_level': {
        if (controls.assessEmpty || progressScores.length === 0) {
          throw { code: 'internal', message: '还没有可评估的练习记录，先练一轮再来评估', retryable: false };
        }
        await sleep(200);
        return {
          level: '高中英语（CEFR B1）',
          score_range: '70–85 分',
          evidence: '最近 12 次练习平均 76 分，时态正确率明显提升，句式多样性仍是短板。',
          strengths: ['能完整表达一件事的经过', '愿意补充细节'],
          weaknesses: ['句式单一，多为简单句', '连接词使用偏少'],
          recommended_role: 'classmate',
          recommended_topics: ['Describe your weekend in a fun way', 'Recommend an animation or a movie you love'],
        };
      }
      case 'define_word': {
        if (controls.failDefine || /fail/i.test(String(args.word))) {
          throw { code: 'model', message: '查词失败：模型返回空结果', retryable: true };
        }
        const w = String(args.word).trim().toLowerCase();
        return {
          word: w,
          phonetic: '/ˈpɪknɪk/',
          part_of_speech: 'n.',
          meaning: '野餐：带食物到户外（公园、郊外）一起吃的活动。',
          example: 'We had a picnic in the park last Sunday.',
          example_zh: '上周日我们在公园野餐。',
          note: '常与 have / go for 搭配：have a picnic / go for a picnic。',
        };
      }
      case 'chat_stream':
        return chatStream(args.history ?? []);
      case 'tts_speak':
        return null;
      case 'asr_transcribe':
        await sleep(400);
        return { text: 'This is a transcribed sentence from the mock recognizer.', confidence: 0.92, engine: 'browser' };
      case 'lan_status':
        return S(lan);
      case 'lan_start':
        lan = { running: true, url: 'http://192.168.1.23:8787', code: '482913' };
        return S(lan);
      case 'lan_stop':
        lan = { running: false, url: null, code: null };
        return S(lan);
      default:
        throw { code: 'internal', message: `mock 未实现的命令: ${cmd}`, retryable: false };
    }
  }
  let lan = { running: false, url: null, code: null };

  // transformCallback 的注册要先于 listen：listen 会先调用 transformCallback 拿到 id，再把 id 传给 invoke。
  const pendingCallbacks = new Map();
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main', windowLabel: 'main' } },
    transformCallback: (cb, once) => {
      const id = ++cbSeq;
      pendingCallbacks.set(id, cb);
      return id;
    },
    convertFileSrc: (p) => p,
    invoke: async (cmd, args) => {
      if (cmd === 'plugin:event|listen') {
        const id = ++cbSeq;
        callbacks.set(id, pendingCallbacks.get(args.handler));
        const set = eventListeners.get(args.event) ?? new Set();
        set.add(id);
        eventListeners.set(args.event, set);
        calls.push({ cmd, args });
        return id;
      }
      return invoke(cmd, args);
    },
  };
  window.isTauri = true;

  if (controls.seed === 'rich') seedRich();
  else if (controls.seed === 'many') seedMany();
  else seedEmpty();
  window.__opensayMock.state = { db, machine, config, progressScores };
})();
