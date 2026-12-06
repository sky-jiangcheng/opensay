import { afterEach, describe, expect, it } from 'vitest';
import { setLang } from '../i18n';
import {
  actionLabel,
  dimensionLabel,
  providerLabel,
  stateLabel,
  verdictLabel,
} from './labels';

afterEach(() => {
  setLang('zh');
});

describe('providerLabel', () => {
  it('已知供应商给出本地化名称', () => {
    expect(providerLabel('ollama')).toBe('Ollama（本地）');
    expect(providerLabel('zhipu')).toBe('智谱 GLM');
  });

  it('未知取值回退原值', () => {
    expect(providerLabel('mystery-provider')).toBe('mystery-provider');
  });

  it('跟随界面语言', () => {
    setLang('en');
    expect(providerLabel('ollama')).toBe('Ollama (Local)');
  });
});

describe('stateLabel', () => {
  it('已知状态给出本地化名称', () => {
    expect(stateLabel('idle')).toBe('待作答');
    expect(stateLabel('turn_complete')).toBe('本轮完成');
  });

  it('未知取值回退原值', () => {
    expect(stateLabel('not_a_state')).toBe('not_a_state');
  });
});

describe('verdictLabel', () => {
  it('已知判定给出文案与配色档位', () => {
    expect(verdictLabel('confirmed')).toEqual({ text: '达标确认', tone: 'warn' });
    expect(verdictLabel('auto_passed')).toEqual({ text: '自动放行', tone: 'good' });
    expect(verdictLabel('needs_correction')).toEqual({ text: '需要修改', tone: 'bad' });
  });

  it('未知取值回退原值，配色回退 warn', () => {
    expect(verdictLabel('mystery')).toEqual({ text: 'mystery', tone: 'warn' });
  });
});

describe('actionLabel', () => {
  it('已知动作给出本地化名称', () => {
    expect(actionLabel('submit')).toBe('提交回答');
    expect(actionLabel('next_turn')).toBe('进入下一轮');
  });

  it('未知取值回退原值', () => {
    expect(actionLabel('mystery_action')).toBe('mystery_action');
  });
});

describe('dimensionLabel', () => {
  it('已知维度按当前语言展示', () => {
    expect(dimensionLabel('语法')).toBe('语法');
    expect(dimensionLabel('用词地道性')).toBe('用词地道性');
  });

  it('名称两侧空白会被忽略', () => {
    expect(dimensionLabel('  连贯性  ')).toBe('连贯性');
  });

  it('自定义维度保持原样', () => {
    expect(dimensionLabel('自定义维度')).toBe('自定义维度');
  });

  it('英文下给出英文维度名', () => {
    setLang('en');
    expect(dimensionLabel('语法')).toBe('Grammar');
  });
});
