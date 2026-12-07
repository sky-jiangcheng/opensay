/**
 * 桌面端入口：挂载应用与样式。
 *
 * 前端只镜像 Rust 后端的类型与呈现，不在浏览器侧重算业务规则，
 * 因此这里不再暴露 window.opensay 调试桥。
 *
 * **样式必须先于 app**：app 启动时要读侧栏宽度上限（--side-cap），
 * 而那是 CSS 里的值。样式没到位就启动，读到的会是空值，
 * 视口上限整条规则会静默失效——窄窗口下侧栏照样按默认宽度铺开。
 */
import './styles/tokens.css';
import './styles/components.css';
import './styles.css';
import './styles/mascots.css';
import './app';
