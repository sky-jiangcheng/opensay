//! 对话式配置向导：选供应商 → 填模型/密钥 → 校验 → 落盘。
//!
//! 规则全部复用 core：`providers` 提供预设，`Config::validate()` 把关，
//! `Secret::from_plaintext()` 加密密钥。明文密钥只存在于本次进程内存。

use opensay_core::{
    build_provider_config, ensure_master_key as core_ensure_master_key, providers, save_master_key,
    ChatOverride, Config, ConfigError,
};
use std::io::{self, BufRead, Write};

pub use opensay_core::{config_path, load_master_into_env};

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

/// 交互版主密钥：已有则复用，否则询问后交给 core 加密落盘。
fn ensure_master_key() -> String {
    if let Some(key) = opensay_core::load_master_key() {
        return key;
    }
    println!("未找到主密钥。它用于加密落盘的 API Key（不是三方服务密钥本身）。");
    println!("留空将随机生成一个（推荐），也可输入自定义值。");
    let input = read_line("主密钥> ").unwrap_or_default();
    let key = if input.is_empty() {
        core_ensure_master_key()
    } else {
        save_master_key(&input);
        input
    };
    println!(
        "主密钥已保存到 {}（权限 600）",
        opensay_core::master_key_path().display()
    );
    key
}

fn choose_provider() -> Option<&'static providers::ProviderSpec> {
    let all = providers::default_registry();
    println!("\n选择模型供应商：");
    for (i, spec) in all.iter().enumerate() {
        let auth = if spec.api_key_required {
            "需 Key"
        } else if spec.id == providers::ProviderId::Custom {
            "可选 Key"
        } else {
            "免 Key"
        };
        println!(
            "  {}. {:<22} {}  — {}",
            i + 1,
            spec.display_name,
            auth,
            spec.note
        );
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
    if input.is_empty() {
        default.to_string()
    } else {
        input
    }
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
        model_id: if chat_id == model_id {
            None
        } else {
            Some(chat_id)
        },
        temperature: Some(temp),
        ..Default::default()
    })
}

/// 运行向导，返回新配置。`base` 是被修改的基准配置（保留阈值、语音、存储路径等），
/// `path` 是保存位置（`--config` 指定时与启动加载的是同一份）。
/// 取消返回 None。
pub fn run(base: &Config, path: &std::path::Path) -> Option<Config> {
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

    // 需要鉴权的供应商必须给 Key；其余供应商也问一次，
    // 因为自建/代理服务（如自定义 OpenAI 兼容端点）往往需要 Token。
    let api_key = if spec.api_key_required {
        let Some(plain) = read_line("API Key> ") else {
            return None;
        };
        if plain.trim().is_empty() {
            println!("该供应商需要 API Key，已取消");
            return None;
        }
        Some(plain.trim().to_string())
    } else {
        match read_line("API Key（留空表示该服务不需要鉴权）> ") {
            Some(plain) if !plain.trim().is_empty() => Some(plain.trim().to_string()),
            _ => None,
        }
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

    let config = match build_provider_config(
        base,
        spec.id,
        &model_id,
        api_key.as_deref(),
        base_url,
        temperature,
        chat,
        &master,
    ) {
        Ok(config) => config,
        Err(e) => {
            eprintln!("配置校验失败：{}", describe_config_error(&e));
            return None;
        }
    };

    let path = match opensay_core::save_config_file_at(&config, path) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("写入配置失败：{e}");
            return None;
        }
    };

    println!("\n✓ 配置已保存到 {}", path.display());
    println!(
        "  供应商：{}  打分模型：{}",
        spec.display_name, config.model.model_id
    );
    println!(
        "  密钥已加密落盘，主密钥保存在 {}，运行时自动读取",
        opensay_core::master_key_path().display()
    );
    Some(config)
}

fn describe_config_error(e: &ConfigError) -> String {
    e.to_string()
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
    run(&Config::default(), &path)
}

/// 配置概览文本（不显示密钥）。供行模式与全屏 TUI 共用。
pub fn summary(config: &Config, path: &std::path::Path) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let _ = writeln!(out, "配置文件：{}", path.display());
    let provider = config
        .model
        .provider
        .map(|p| p.as_str())
        .unwrap_or("(未指定)");
    let _ = writeln!(out, "  provider : {provider}");
    let _ = writeln!(out, "  打分模型 : {}", config.model.model_id);
    let _ = writeln!(
        out,
        "  base_url : {}",
        config.model.base_url.as_deref().unwrap_or("(供应商预设)")
    );
    let _ = writeln!(
        out,
        "  API Key  : {}",
        if config.model.api_key.is_some() {
            "已加密保存"
        } else {
            "未设置"
        }
    );
    if let Some(chat) = &config.model.chat {
        let _ = writeln!(out, "  对话模型 : {:?}", chat.model_id);
    }
    let _ = writeln!(out, "  数据库   : {}", config.persistence.db_path);
    out
}

/// 打印当前配置概览（不显示密钥）。
pub fn show(config: &Config, path: &std::path::Path) {
    print!("{}", summary(config, path));
}
