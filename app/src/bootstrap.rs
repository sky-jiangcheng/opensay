//! 两个前端壳共用的启动装配：配置加载、仓储打开、服务构造。

use opensay_core::Config;
use opensay_model::OpenAiClient;
use opensay_store::SqliteRepo;

use crate::{CoachHandle, CoachService};

/// 装配好的练习服务；配置单独返回，供壳层读取展示。
pub struct App {
    pub config: Config,
    pub service: CoachService,
}

impl App {
    /// 从配置文件启动。路径不存在时回退到默认配置。
    pub fn load(path: impl AsRef<std::path::Path>) -> Result<Self, opensay_core::CoachError> {
        let config = Config::load(path).map_err(opensay_core::CoachError::from)?;
        Ok(Self::from_config(config))
    }

    pub fn from_config(config: Config) -> Self {
        let model = OpenAiClient::new().expect("初始化 HTTP 客户端失败");
        let repo = open_repo(&config);
        let coach = CoachHandle::spawn(Box::new(repo), config.correction.thresholds);
        App {
            config,
            service: CoachService::new(model, coach),
        }
    }
}

fn expand_tilde(path: &str) -> String {
    if let Some(rest) = path.strip_prefix("~/") {
        if let Ok(home) = std::env::var("HOME") {
            return format!("{home}/{rest}");
        }
    }
    path.to_string()
}

/// 打开数据库；失败时回退到内存库，保证应用仍能启动。
pub fn open_repo(config: &Config) -> SqliteRepo {
    let path = expand_tilde(&config.persistence.db_path);
    if let Some(parent) = std::path::Path::new(&path).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    SqliteRepo::open(&path).unwrap_or_else(|e| {
        eprintln!("打开数据库失败（{e}），回退到内存库");
        SqliteRepo::open(":memory:").expect("内存库应可用")
    })
}
