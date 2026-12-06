/**
 * 桌面端入口：挂载应用与样式。
 *
 * 前端只镜像 Rust 后端的类型与呈现，不在浏览器侧重算业务规则，
 * 因此这里不再暴露 window.opensay 调试桥。
 */
import './app';
import './styles/tokens.css';
import './styles/components.css';
import './styles.css';
import './styles/mascots.css';
