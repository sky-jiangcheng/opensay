/**
 * 教练侧的纯逻辑：从老师回复里提取追问。
 *
 * 「给老师的反馈消息」不在这里——那是对模型的指令，措辞由 Rust core 统一
 * 生成（`opensay_core::prompt::coach_feedback_prompt`），
 * 前端再抄一份迟早会漂。
 */

/** 从老师回复的末尾提取追问；没有追问时本轮继续沿用原话题。 */
export function followUpQuestion(reply: string): string | null {
  const lines = reply.split('\n').reverse();
  for (const line of lines) {
    const clean = line.replace(/^[-*#>\s]+/, '').trim();
    const questions = clean.match(/[^。！？!?]*[?？]/g);
    if (!questions?.length) continue;
    const question = questions[questions.length - 1].trim().replace(/^[*_]+|[*_]+$/g, '');
    if (question) return question.slice(0, 500);
  }
  return null;
}
