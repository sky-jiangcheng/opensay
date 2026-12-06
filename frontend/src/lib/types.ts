/** 前端局部类型：只描述界面形态，不承载领域规则。 */

/**
 * 对话气泡的角色。
 *
 * `hint` 是陪练里额外出现的那个说中文的角色（小译）：
 * 它只做中文提示，不进英语对话的上下文。
 */
export type Role = 'user' | 'coach' | 'hint' | 'system';

/** 主视图：对话画布或练习轨迹。 */
export type View = 'chat' | 'timeline';

/** 输入区模式：陪练（打分）或自由对话。 */
export type Mode = 'coach' | 'free';

/** 主题选择。 */
export type Theme = 'system' | 'light' | 'dark';

/** 界面语言。 */
export type Lang = 'zh' | 'en';

/** 语音输入状态；识别结果只回填输入框，不自动提交。 */
export type MicState = 'idle' | 'starting' | 'listening' | 'transcribing';
