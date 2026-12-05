mod commands;
pub mod lan_server;

use opensay_app::App;
use std::sync::{Arc, Mutex};
use tracing_subscriber::EnvFilter;

/// Tauri 托管状态：可变配置 + 编排层句柄 + 局域网服务。
///
/// 配置用 `Arc<Mutex<_>>` 是为了让局域网线程按需读取最新配置快照，
/// 保存配置后无需重启服务即可同步给 iOS。
pub struct AppState {
    pub config: Arc<Mutex<opensay_core::Config>>,
    pub service: opensay_app::CoachService,
    pub lan: lan_server::LanServer,
}

/// 初始化日志。`RUST_LOG` 优先，默认只输出 opensay 自己的 info 及以上。
fn init_tracing() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("opensay=info,warn"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(true)
        .try_init();
}

pub fn run() {
    init_tracing();
    opensay_core::load_master_into_env();

    // 启动时加载本地配置（CLI 与桌面端共用同一份）；没有则用默认配置。
    let config = match opensay_core::Config::load(opensay_core::config_path()) {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!("加载本地配置失败，改用默认配置: {e}");
            opensay_core::Config::default()
        }
    };

    let app = App::from_config(config);
    let state = AppState {
        config: Arc::new(Mutex::new(app.config)),
        service: app.service,
        lan: lan_server::LanServer::default(),
    };

    tauri::Builder::default()
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            commands::get_config,
            commands::save_config,
            commands::validate_config,
            commands::save_config_file,
            commands::load_config_file,
            commands::configure_provider,
            commands::get_snapshot,
            commands::submit_answer,
            commands::cancel_submit,
            commands::record_message,
            commands::apply_score,
            commands::apply_raw_score,
            commands::score_answer,
            commands::chat_stream,
            commands::tts_speak,
            commands::asr_transcribe,
            commands::lan_start,
            commands::lan_stop,
            commands::lan_status,
            commands::next_turn,
            commands::reset_practice,
            commands::start_session,
            commands::restore_session,
            commands::get_session_history,
            commands::list_sessions,
            commands::search_sessions,
            commands::set_session_pinned,
            commands::rename_session,
            commands::delete_session,
            commands::export_session,
            commands::low_score_turns,
            commands::list_mistakes,
            commands::get_session,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
