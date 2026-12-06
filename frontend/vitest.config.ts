import { defineConfig } from 'vitest/config';

/**
 * 单元测试配置。
 *
 * 只覆盖不依赖 DOM 的纯函数：界面逻辑跑在浏览器里，规则判定在 Rust core，
 * 两者都不需要 jsdom 环境。
 */
export default defineConfig({
  test: {
    environment: 'node',
    include: ['src/**/*.test.ts'],
  },
});
