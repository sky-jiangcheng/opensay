/** 教练侧的纯逻辑：从老师回复里提取追问、拼接带评分的反馈提示词。 */
import type { ScoreReport } from '../types/desktop';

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

/** 对话反馈必须看到评分，避免低分回答收到完全相反的口头评价。 */
export function coachFeedbackPrompt(
  prompt: string,
  answer: string,
  report: ScoreReport,
): string {
  const dimensions = report.dimensions
    .map((d) => `- ${d.name}：${d.score}/100${d.comment ? `；${d.comment}` : ''}`)
    .join('\n');
  return `当前问题：${prompt}\n我的回答：${answer}\n\n本次评分：${report.total}/100\n${dimensions}\n请结合以上评分回应，语气与分数保持一致，并自然提出一个下一步问题。`;
}
