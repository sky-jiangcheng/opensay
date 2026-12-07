/**
 * 「开口家族」的文案：角色会说话，所以文案也归家族管。
 *
 * 单独成文件而不是塞进 zh.ts / en.ts，是为了和界面文案解耦：
 * 家族成员增减时只改这里，不动主字典。
 */

export const familyZh: Record<string, string> = {
  'family.empty.sessions': '还没有练习记录。开一句，小卡就跟你练上了。',
  'family.empty.timeline': '还没有练习轨迹。练一轮，这里会记下每一步。',
  'family.empty.mistakes': '没有低于 {below} 分的记录，很稳。',
  'family.empty.progress': '还没有打分记录。练一轮就能看到趋势。',
  'family.empty.restore': '这个会话还没有消息，直接开始作答吧。',

  'family.score.pass': '这句可以了。',
  'family.score.retry': '再来一遍，这句我们再磨一下。',

  'family.listening': '正在听…',

  'family.who.kou': '阿叩',
  'family.who.grey': '格瑞',
  'family.who.ka': '小卡',
  'family.who.mum': '妈妈',
  'family.who.dad': '爸爸',
  'family.who.pulu': '噗噜',
  'family.who.yi': '小译',
  'family.who.hint': '开口家族',

  'family.role.kou': '就是你——整个产品里的主角',
  'family.role.grey': '帮你纠错的严谨老师',
  'family.role.ka': '你的同桌，最爱和你八卦',
  'family.role.mum': '总在催你早睡的那个',
  'family.role.dad': '带你运动、带你修东西的那个',
  'family.role.pulu': '窗台上的小鹦鹉，天真好逗',
  'family.role.yi': '坐在旁边的中文提示助手',

  'family.settings.title': '开口家族',
  'family.settings.note': '界面里的每个角色都有分工，认脸比记图标快。',

  // --- 等级与奖牌 ---
  'profile.name': '阿叩',
  'profile.level': 'Lv.{level}',
  'profile.best': '最高 {score} 分',

  'award.crown': '通关 {count} 次',
  'award.gold': '金牌 {count} 枚',
  'award.silver': '银牌 {count} 枚',
  'award.bronze': '铜牌 {count} 枚',

  'award.round.crown': '通关',
  'award.round.gold': '金牌',
  'award.round.silver': '银牌',
  'award.round.bronze': '铜牌',
};

export const familyEn: Record<string, string> = {
  'family.empty.sessions': 'No practice yet — say one sentence and Ka is in.',
  'family.empty.timeline': 'No trail yet — one round records every step.',
  'family.empty.mistakes': 'Nothing below {below} — solid so far.',
  'family.empty.progress': 'No scores yet — one round shows the trend.',
  'family.empty.restore': 'No messages in this session yet — just start answering.',

  'family.score.pass': "That's it.",
  'family.score.retry': 'One more go — let us polish this line.',

  'family.listening': 'Listening…',

  'family.who.kou': 'Kou',
  'family.who.grey': 'Grey',
  'family.who.ka': 'Ka',
  'family.who.mum': 'Mum',
  'family.who.dad': 'Dad',
  'family.who.pulu': 'Pulu',
  'family.who.yi': 'Yi',
  'family.who.hint': 'The OpenSay family',

  'family.role.kou': 'You — the main character of the whole app',
  'family.role.grey': 'The strict proofreader',
  'family.role.ka': 'Your seatmate, always up for gossip',
  'family.role.mum': 'The one who nags you into bed',
  'family.role.dad': 'The one who fixes things with you',
  'family.role.pulu': 'The little parrot on the windowsill',
  'family.role.yi': 'The Chinese-tutoring buddy sitting next to you',

  'family.settings.title': 'The OpenSay family',
  'family.settings.note': 'Every character has a job — recognising faces is faster than reading icons.',

  // --- level & medals ---
  'profile.name': 'Kou',
  'profile.level': 'Lv.{level}',
  'profile.best': 'Best {score}',

  'award.crown': 'Cleared {count}×',
  'award.gold': 'Gold {count}×',
  'award.silver': 'Silver {count}×',
  'award.bronze': 'Bronze {count}×',

  'award.round.crown': 'Cleared',
  'award.round.gold': 'Gold',
  'award.round.silver': 'Silver',
  'award.round.bronze': 'Bronze',
};

export const familyJa: Record<string, string> = {
  'family.empty.sessions': 'まだ練習記録がありません。一言話せばカーが相手をします。',
  'family.empty.timeline': 'まだ軌跡がありません。1ラウンドで各ステップが記録されます。',
  'family.empty.mistakes': '{below} 未満の記録はありません。安定しています。',
  'family.empty.progress': 'まだ採点記録がありません。1ラウンドで傾向が見えます。',
  'family.empty.restore': 'このセッションはまだメッセージがありません。そのまま回答を始めてください。',

  'family.score.pass': 'これで十分です。',
  'family.score.retry': 'もう一度。この一文をもう少し磨きましょう。',

  'family.listening': '聞き取り中…',

  'family.who.kou': 'コウ',
  'family.who.grey': 'グレイ',
  'family.who.ka': 'カー',
  'family.who.mum': 'お母さん',
  'family.who.dad': 'お父さん',
  'family.who.pulu': 'プル',
  'family.who.yi': 'イー',
  'family.who.hint': '開口ファミリー',

  'family.role.kou': 'あなた自身——このアプリの主人公',
  'family.role.grey': '間違いを直してくれる厳しい先生',
  'family.role.ka': '隣の席の同級生。噂話が大好き',
  'family.role.mum': '早く寝なさいと急かす人',
  'family.role.dad': '運動や修理に連れ出してくれる人',
  'family.role.pulu': '窓辺の小さなインコ。無邪気で可愛い',
  'family.role.yi': '隣に座っている中国語のヒント役',

  'family.settings.title': '開口ファミリー',
  'family.settings.note': '画面の登場人物にはそれぞれ役割があります。アイコンより顔で覚えるほうが早いです。',

  'profile.name': 'コウ',
  'profile.level': 'Lv.{level}',
  'profile.best': '最高 {score} 点',

  'award.crown': '{count} 回クリア',
  'award.gold': '金メダル {count} 個',
  'award.silver': '銀メダル {count} 個',
  'award.bronze': '銅メダル {count} 個',

  'award.round.crown': 'クリア',
  'award.round.gold': '金',
  'award.round.silver': '銀',
  'award.round.bronze': '銅',
};

export const familyDe: Record<string, string> = {
  'family.empty.sessions': 'Noch keine Übung — ein Satz und Ka ist dabei.',
  'family.empty.timeline': 'Noch kein Verlauf — eine Runde hält jeden Schritt fest.',
  'family.empty.mistakes': 'Nichts unter {below} — stabil bisher.',
  'family.empty.progress': 'Noch keine Bewertungen — eine Runde zeigt den Trend.',
  'family.empty.restore': 'Diese Sitzung hat noch keine Nachrichten — einfach antworten.',

  'family.score.pass': 'Das passt.',
  'family.score.retry': 'Noch einmal — wir feilen an diesem Satz.',

  'family.listening': 'Hört zu…',

  'family.who.kou': 'Kou',
  'family.who.grey': 'Grey',
  'family.who.ka': 'Ka',
  'family.who.mum': 'Mama',
  'family.who.dad': 'Papa',
  'family.who.pulu': 'Pulu',
  'family.who.yi': 'Yi',
  'family.who.hint': 'Die OpenSay-Familie',

  'family.role.kou': 'Du — die Hauptfigur der ganzen App',
  'family.role.grey': 'Der strenge Korrektor',
  'family.role.ka': 'Deine Sitznachbarin, immer für Klatsch zu haben',
  'family.role.mum': 'Die dich ins Bett nörgelt',
  'family.role.dad': 'Der mit dir Dinge repariert',
  'family.role.pulu': 'Der kleine Papagei auf der Fensterbank',
  'family.role.yi': 'Der Chinesisch-Helfer an deiner Seite',

  'family.settings.title': 'Die OpenSay-Familie',
  'family.settings.note': 'Jede Figur hat eine Aufgabe — Gesichter merkt man sich schneller als Symbole.',

  'profile.name': 'Kou',
  'profile.level': 'Lv.{level}',
  'profile.best': 'Bestes {score}',

  'award.crown': '{count}× geschafft',
  'award.gold': 'Gold {count}×',
  'award.silver': 'Silber {count}×',
  'award.bronze': 'Bronze {count}×',

  'award.round.crown': 'Geschafft',
  'award.round.gold': 'Gold',
  'award.round.silver': 'Silber',
  'award.round.bronze': 'Bronze',
};

export const familyEs: Record<string, string> = {
  'family.empty.sessions': 'Aún sin práctica: di una frase y Ka se pone.',
  'family.empty.timeline': 'Aún sin rastro: una ronda registra cada paso.',
  'family.empty.mistakes': 'Nada por debajo de {below}: vas firme.',
  'family.empty.progress': 'Aún sin puntuaciones: una ronda muestra la tendencia.',
  'family.empty.restore': 'Esta sesión aún no tiene mensajes: empieza a responder.',

  'family.score.pass': 'Eso es.',
  'family.score.retry': 'Otra vez: pulimos esta frase.',

  'family.listening': 'Escuchando…',

  'family.who.kou': 'Kou',
  'family.who.grey': 'Grey',
  'family.who.ka': 'Ka',
  'family.who.mum': 'Mamá',
  'family.who.dad': 'Papá',
  'family.who.pulu': 'Pulu',
  'family.who.yi': 'Yi',
  'family.who.hint': 'La familia OpenSay',

  'family.role.kou': 'Tú: el protagonista de toda la app',
  'family.role.grey': 'El corrector estricto',
  'family.role.ka': 'Tu compañera de pupitre, siempre lista para el cotilleo',
  'family.role.mum': 'La que te insiste para que te acuestes',
  'family.role.dad': 'El que arregla cosas contigo',
  'family.role.pulu': 'El lorito de la ventana',
  'family.role.yi': 'El ayudante de chino sentado a tu lado',

  'family.settings.title': 'La familia OpenSay',
  'family.settings.note': 'Cada personaje tiene su papel: las caras se recuerdan antes que los iconos.',

  'profile.name': 'Kou',
  'profile.level': 'Lv.{level}',
  'profile.best': 'Mejor {score}',

  'award.crown': '{count}× superadas',
  'award.gold': 'Oro {count}×',
  'award.silver': 'Plata {count}×',
  'award.bronze': 'Bronce {count}×',

  'award.round.crown': 'Superada',
  'award.round.gold': 'Oro',
  'award.round.silver': 'Plata',
  'award.round.bronze': 'Bronce',
};
