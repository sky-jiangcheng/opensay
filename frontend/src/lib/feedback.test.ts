import { describe, expect, it } from 'vitest';
import { followUpQuestion } from './feedback';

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
