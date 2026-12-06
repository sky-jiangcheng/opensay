import { describe, expect, it } from 'vitest';
import { coachFeedbackPrompt, followUpQuestion } from './feedback';
import type { ScoreReport } from '../types/desktop';

const report: ScoreReport = {
  dimensions: [
    { name: '语法', score: 60, weight: 0.3, comment: '时态不一致' },
    { name: '连贯性', score: 80, weight: 0.2, comment: null },
  ],
  total: 70,
  comments: [],
};

describe('followUpQuestion', () => {
  it('提取回复末尾的追问', () => {
    expect(followUpQuestion('Nice answer! What else do you usually do?')).toBe(
      'What else do you usually do?',
    );
  });

  it('取最后一行里的追问', () => {
    const reply = 'First question?\nSecond question?\nLast one?';
    expect(followUpQuestion(reply)).toBe('Last one?');
  });

  it('支持中文问号', () => {
    expect(followUpQuestion('不错！你还想练什么？')).toBe('你还想练什么？');
  });

  it('没有追问时返回 null', () => {
    expect(followUpQuestion('Great job, keep going.')).toBeNull();
  });

  it('去掉列表符号与强调符号', () => {
    expect(followUpQuestion('- **Can you say more?**')).toBe('Can you say more?');
  });

  it('追问过长时截断到 500 字符', () => {
    const long = `${'a'.repeat(600)}?`;
    expect(followUpQuestion(long)).toHaveLength(500);
  });
});

describe('coachFeedbackPrompt', () => {
  it('把评分与维度写进提示词', () => {
    const prompt = coachFeedbackPrompt('Describe your weekend', 'I go hiking.', report);
    expect(prompt).toContain('Describe your weekend');
    expect(prompt).toContain('I go hiking.');
    expect(prompt).toContain('70/100');
    expect(prompt).toContain('- 语法：60/100；时态不一致');
    expect(prompt).toContain('- 连贯性：80/100');
  });

  it('没有维度时也不报错', () => {
    const prompt = coachFeedbackPrompt('topic', 'answer', {
      dimensions: [],
      total: 50,
      comments: [],
    });
    expect(prompt).toContain('50/100');
  });
});
