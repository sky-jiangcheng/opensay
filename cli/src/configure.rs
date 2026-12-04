//! 对话式配置向导：选供应商 → 填模型/密钥 → 校验 → 落盘。
//!
//! 规则全部复用 core：`providers` 提供预设，`Config::validate()` 把关，
//! `Secret::from_plaintext()` 加密密钥。明文密钥只存在于本次进程内存。

use opensay_core::{
    providers, ChatOverride, Config, ConfigError, ModelConfig, ModelSource, Secret,
};
use std::io::{self, BufRead, Write};
use std::path::PathBuf;

const MASTER_ENV: &str = "OPENSAY_MASTER_KEY";

pub fn config_path() -> PathBuf {
    let base = std::env::var("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".config"));
    base.join("opensay").join("config.json")
}

fn master_key_path() -> PathBuf {
    config_path().with_file_name("master.key")
}

/// 读一行输入；EOF（管道/CI 无输入）返回 None，调用方必须据此取消或取默认值。
fn read_line(prompt: &str) -> Option<String> {
    print!("{prompt}");
    let _ = io::stdout().flush();
    let mut line = String::new();
    match io::stdin().lock().read_line(&mut line) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(line.trim().to_string()),
    }
}

/// 读主密钥：环境变量 → 本地文件 → 引导用户创建。
fn ensure_master_key() -> String {
    if let Ok(key) = std::env::var(MASTER_ENV) {
        if !key.is_empty() {
            return key;
        }
    }
    let path = master_key_path();
    if let Ok(key) = std::fs::read_to_string(&path) {
        let key = key.trim().to_string();
        if !key.is_empty() {
            return key;
        }
    }

    println!("未找到主密钥。它用于加密落盘的 API Key（不是三方服务密钥本身）。");
    println!("留空将随机生成一个（推荐），也可输入自定义值。");
    let mut key = read_line("主密钥> ").unwrap_or_default();
    if key.is_empty() {
        key = format!("opensay-{}-{:x}", std::process::id(), rand_u64());
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::write(&path, &key).is_err() {
        eprintln!("警告：无法写入 {}，本次仍可继续，但重启后需重新输入", path.display());
    } else {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
        println!("主密钥已保存到 {}（权限 600）", path.display());
    }
    key
}

fn rand_u64() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
        ^ (std::process::id() as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

fn choose_provider() -> Option<&'static providers::ProviderSpec> {
    let all = providers::default_registry();
    println!("\n选择模型供应商：");
    for (i, spec) in all.iter().enumerate() {
        let auth = if spec.api_key_required { "需 Key" } else { "免 Key" };
        println!("  {}. {:<22} {}  — {}", i + 1, spec.display_name, auth, spec.note);
        if let Some(url) = spec.base_url {
            println!("     {}", url);
        }
    }
    loop {
        let Some(input) = read_line("\n编号或名称（q 取消）> ") else {
            return None;
        };
        if input.eq_ignore_ascii_case("q") {
            return None;
        }
        let picked_id = input
            .parse::<usize>()
            .ok()
            .and_then(|n| all.get(n - 1).map(|s| s.id))
            .or_else(|| providers::lookup_str(&input).map(|s| s.id));
        match picked_id.and_then(providers::lookup) {
            Some(spec) => return Some(spec),
            None => println!("无效选择，输入 1-{} 或供应商名称", all.len()),
        }
    }
}

fn ask(prompt: &str, default: &str) -> String {
    let input = read_line(&format!("{prompt}（默认 {default}）> ")).unwrap_or_default();
    if input.is_empty() { default.to_string() } else { input }
}

fn configure_chat(model_id: &str, temperature: f32) -> Option<ChatOverride> {
    let answer = read_line("对话模型是否与打分不同？(y/N) > ").unwrap_or_default();
    if !answer.eq_ignore_ascii_case("y") {
        return None;
    }
    let chat_id = ask("对话模型名", model_id);
    let temp = ask("对话温度", &temperature.to_string())
        .parse()
        .unwrap_or(temperature);
    Some(ChatOverride {
        model_id: if chat_id == model_id { None } else { Some(chat_id) },
        temperature: if temp == temperature { None } else { Some(temp) },
        ..Default::default()
    })
}

/// 运行向导，返回新配置。取消返回 None。
pub fn run() -> Option<Config> {
    println!("=== OpenSay provider 配置 ===\n");

    let spec = choose_provider()?;
    println!("\n已选：{}", spec.display_name);

    let master = ensure_master_key();
    let Some(model_id) = read_line("打分模型名> ") else {
        return None;
    };
    if model_id.is_empty() {
        println!("模型名不能为空，已取消");
        return None;
    }

    let api_key = if spec.api_key_required {
        let Some(plain) = read_line("API Key> ") else {
            return None;
        };
        if plain.is_empty() {
            println!("该供应商需要 API Key，已取消");
            return None;
        }
        Some(Secret::from_plaintext(&plain, &master))
    } else {
        None
    };

    let base_url = spec.base_url.map(str::to_string);
    let base_url = if base_url.is_none() {
        let Some(url) = read_line("base_url（OpenAI 兼容端点）> ") else {
            return None;
        };
        if url.is_empty() {
            println!("该供应商必须提供 base_url，已取消");
            return None;
        }
        Some(url)
    } else {
        let url = ask("base_url", base_url.as_deref().unwrap());
        Some(url)
    };

    let temperature: f32 = ask("打分温度", "0.3").parse().unwrap_or(0.3);
    let chat = configure_chat(&model_id, 0.7);

    let mut config = Config::default();
    let mut model = ModelConfig {
        source: if spec.id == providers::ProviderId::Ollama {
            ModelSource::Local
        } else {
            ModelSource::ThirdParty
        },
        provider: Some(spec.id),
        base_url,
        model_id,
        api_key,
        temperature,
        chat,
        max_tokens: config.model.max_tokens,
        timeout_secs: config.model.timeout_secs,
    };
    // 对话默认用更高温度，不继承打分的低温度。
    if let Some(ref mut c) = model.chat {
        if c.temperature.is_none() {
            c.temperature = Some(0.7);
        }
    }
    config.model = model;

    if let Err(e) = config.validate() {
        eprintln!("配置校验失败：{}", describe_config_error(&e));
        return None;
    }

    let path = config_path();
    if let Some(parent) = path.parent() {
        if let Err(e) = std::fs::create_dir_all(parent) {
            eprintln!("创建配置目录失败：{e}");
            return None;
        }
    }
    let json = match config.to_pretty_json() {
        Ok(j) => j,
        Err(e) => {
            eprintln!("序列化配置失败：{e}");
            return None;
        }
    };
    if let Err(e) = std::fs::write(&path, json) {
        eprintln!("写入配置失败：{e}");
        return None;
    }

    println!("\n✓ 配置已保存到 {}", path.display());
    println!("  供应商：{}  打分模型：{}", spec.display_name, config.model.model_id);
    println!("  密钥已加密落盘；运行时请设置环境变量：");
    println!("    export {MASTER_ENV}='<你的主密钥>'");
    println!("  （CLI 已在本机保存一份，正常情况下无需手动设置）");
    Some(config)
}

fn describe_config_error(e: &ConfigError) -> String {
    e.to_string()
}

/// 把本地主密钥注入环境变量，供 `CoachService` 解密使用。
/// 环境变量已存在时不覆盖。
pub fn load_master_into_env() {
    if std::env::var(MASTER_ENV).map(|v| !v.is_empty()).unwrap_or(false) {
        return;
    }
    if let Ok(key) = std::fs::read_to_string(master_key_path()) {
        let key = key.trim().to_string();
        if !key.is_empty() {
            std::env::set_var(MASTER_ENV, key);
        }
    }
}

/// 启动时若配置不存在，引导用户配置。返回 None 表示用户取消。
pub fn ensure_config() -> Option<Config> {
    let path = config_path();
    if path.exists() {
        return None;
    }
    println!("首次运行：未找到 {}", path.display());
    let Some(answer) = read_line("现在配置模型 provider？(Y/n) > ") else {
        return None;
    };
    if answer.eq_ignore_ascii_case("n") {
        return None;
    }
    run()
}

/// 打印当前配置概览（不显示密钥）。
pub fn show(config: &Config) {
    println!("配置文件：{}", config_path().display());
    println!("  provider : {:?}", config.model.provider);
    println!("  打分模型 : {}", config.model.model_id);
    println!("  base_url : {:?}", config.model.base_url);
    println!("  API Key  : {}", if config.model.api_key.is_some() { "已加密保存" } else { "未设置" });
    if let Some(chat) = &config.model.chat {
        println!("  对话模型 : {:?}", chat.model_id);
    }
    println!("  数据库   : {}", config.persistence.db_path);
}
