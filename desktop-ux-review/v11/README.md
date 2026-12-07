# 全界面巡检工具

用 Playwright 驱动本机 Chrome，注入 mock Tauri IPC，把 OpenSay 的每个界面、每个按钮、
每个弹层点一遍，逐屏截图 + 版面体检（遮挡 / 裁切 / 截断 / 出界 / 过小点击目标 /
无名按钮 / 坏图 / 横向滚动 / 控制台错误）。

结论与问题清单见 [`../REPORT-2026-12-06.md`](../REPORT-2026-12-06.md)。

## 跑法

```bash
# 1) 开发服务器（前端源码）
cd ../../frontend && npx vite --port 5173 --strictPort

# 2) 巡检（源码）
cd ../desktop-ux-review/v11 && node run.mjs          # 全部场景
node run.mjs S04                                     # 只跑某个场景

# 3) 巡检（打进 app 的那批字节）
cd ../../frontend && npm run build
cd ../desktop-ux-review/v11 && node serve-dist.mjs &  # 静态伺服 dist 到 :5178
OPENSAY_APP_URL=http://localhost:5178/ node run.mjs
```

产物：`shots/`（截图）与 `checks-v11.json`（每屏的体检结果 + 步骤成败）。

## 文件

| 文件 | 作用 |
|---|---|
| `lib.mjs` | 巡检基座：启动 Chrome、注入 mock、截图、版面体检 |
| `mock.js` | Tauri IPC 的 mock：会话、评分、设置、词典、LAN 等后端行为 |
| `run.mjs` | 11 个场景、61 个交互步骤（`scenario('S01', …)` 可增删） |
| `serve-dist.mjs` | 把 `frontend/dist` 伺服到 :5178，用来验打包产物 |

## 关键约定

- **遮挡要按祖先滚动容器裁切后再算**：滚动区外的元素屏幕上根本没画，
  用原始 bounding box 算会误报（曾把「评分卡压住顶栏」报成 5 处，假的）。
- **mock 要做 camelCase → snake_case 参数转换**：真 Tauri 会转，
  不转的话 `save_settings` 读到的 `model_id` 全是 undefined，界面会显示
  「DeepSeek · undefined」这种假故障。
- **`waitForSelector` 等「隐藏」要用 `{ state: 'attached' }`**：
  默认等的是「可见」，而 `.hidden` 的元素本来就不可见。
- **改前端源码时别在巡检跑的过程中改**：Vite 会整页刷新，场景会被打断，
  出来的失败多半是热更新造成的假故障。
