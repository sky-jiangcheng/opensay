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
  'family.who.pulu': '噗噜',
  'family.who.hint': '开口家族',

  'family.role.kou': '陪你练口语的鼓励教练',
  'family.role.grey': '帮你纠错的严谨老师',
  'family.role.ka': '没记录时陪你等的伙伴',
  'family.role.pulu': '你开口时认真听的云雀',

  'family.settings.title': '开口家族',
  'family.settings.note': '界面里的每个角色都有分工，认脸比记图标快。',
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
  'family.who.pulu': 'Pulu',
  'family.who.hint': 'The OpenSay family',

  'family.role.kou': 'Your encouraging practice coach',
  'family.role.grey': 'The strict proofreader',
  'family.role.ka': 'Your buddy for empty states',
  'family.role.pulu': 'The cloud bird that listens',

  'family.settings.title': 'The OpenSay family',
  'family.settings.note': 'Every character has a job — recognising faces is faster than reading icons.',
};
