//! 两个前端壳共用的启动装配：配置加载、仓储打开、服务构造。

use opensay_core::{expand_tilde, Config};
use opensay_model::OpenAiClient;
use opensay_store::SqliteRepo;

use crate::{CoachHandle, CoachService};

/// 装配好的练习服务；配置单独返回，供壳层读取展示。
pub struct App {
    pub config: Config,
    pub service: CoachService,
    /// 启动降级警告。壳层必须展示，避免用户误以为数据已持久化。
    pub startup_warnings: Vec<String>,
}

impl App {
    /// 从配置文件启动。路径不存在时回退到默认配置。
    pub fn load(path: impl AsRef<std::path::Path>) -> Result<Self, opensay_core::CoachError> {
        let config = Config::load(path).map_err(opensay_core::CoachError::from)?;
        Ok(Self::from_config(config))
    }

    pub fn from_config(config: Config) -> Self {
        let model = OpenAiClient::new().expect("初始化 HTTP 客户端失败");
        let (repo, warning) = open_repo(&config);
        let coach = CoachHandle::spawn(Box::new(repo), config.correction.thresholds);
        App {
            config,
            service: CoachService::new(model, coach),
            startup_warnings: warning.into_iter().collect(),
        }
    }
}

/// 打开数据库；失败时回退到内存库，同时返回必须展示给用户的警告。
pub fn open_repo(config: &Config) -> (SqliteRepo, Option<String>) {
    let path = expand_tilde(&config.persistence.db_path);
    if let Some(parent) = std::path::Path::new(&path).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    match SqliteRepo::open(&path) {
        Ok(repo) => (repo, None),
        Err(e) => {
            let warning = format!(
                "数据库 {} 打开失败：{e}。本次练习只保存在内存中，退出后不会保留。",
                path
            );
            tracing::warn!("{warning}");
            (
                SqliteRepo::open(":memory:").expect("内存库应可用"),
                Some(warning),
            )
        }
    }
}
