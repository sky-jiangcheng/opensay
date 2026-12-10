/** 前端局部类型：只描述界面形态，不承载领域规则。 */

/**
 * 对话气泡的角色。
 *
 * `hint` 是陪练里额外出现的那个说中文的角色（小译）：
 * 它只做中文提示，不进英语对话的上下文。
 */
export type Role = 'user' | 'coach' | 'hint' | 'system';

/**
 * 界面上的对话气泡类型：`translation` 是翻译模式下贴在用户气泡下的译文，
 * 它属于用户那条消息，不作为独立一轮出现。
 */
export type MessageRole = Role | 'translation';

/**
 * 一级视图：练习、洞察、设置。
 *
 * 练习是**会话内的**工作台（对话 + 轨迹），洞察与设置是**全局**的。
 * 会话内视图不再与全局视图平级占一级导航位，避免「这一段 vs 全部」混在一组 tab 里。
 */
export type View = 'practice' | 'insights' | 'settings';

/**
 * 练习视图内的子分段：对话画布与练习轨迹。
 *
 * 两者都是当前这一段会话的内容，切换时不丢话题上下文，
 * 因此收在练习视图内部，而不是上升为一级导航。
 */
export type PracticeTab = 'chat' | 'timeline';

/** 输入区模式：陪练（打分）、助力（气泡下给更优表达），或翻译（母语进、目标语言出）。 */
export type Mode = 'coach' | 'boost' | 'translate' | 'writing';

/** 主题选择。 */
export type Theme = 'system' | 'light' | 'dark';

/** 界面语言。 */
export type Lang = 'zh' | 'en' | 'ja' | 'de' | 'es';

/** 语音输入状态；识别结果只回填输入框，不自动提交。 */
export type MicState = 'idle' | 'starting' | 'listening' | 'transcribing';
