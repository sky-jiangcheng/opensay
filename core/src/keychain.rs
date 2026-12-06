//! 系统钥匙串：主密钥的首选存放位置。
//!
//! 零外部依赖——直接调用平台自带的命令行工具，不破坏 `cargo test --offline`。
//! 任何失败都按「不可用」处理，由 `config` 层回退到 `master.key` 文件。
//! 设置 `OPENSAY_NO_KEYCHAIN=1` 可显式禁用（CI / 无桌面会话环境）。
//!
//! 已知限制：macOS / Windows 的密钥通过命令行参数传入，短时可见于进程列表；
//! 仍优于明文落盘。Linux 的 `secret-tool` 走 stdin，无此问题。

use std::process::{Command, Stdio};

const SERVICE: &str = "opensay-master-key";
const ACCOUNT: &str = "opensay";
pub const DISABLE_ENV: &str = "OPENSAY_NO_KEYCHAIN";

#[derive(Clone, Copy)]
enum Op {
    Load,
    Save,
    Delete,
}

/// 从系统钥匙串读取主密钥。不存在或不可用时返回 `None`。
pub fn load() -> Option<String> {
    call(Op::Load, None).filter(|s| !s.is_empty())
}

/// 写入主密钥。失败返回 `false`，调用方仍应保留文件回退。
pub fn save(key: &str) -> bool {
    call(Op::Save, Some(key)).is_some()
}

/// 删除主密钥条目。失败返回 `false`。
pub fn delete() -> bool {
    call(Op::Delete, None).is_some()
}

fn disabled() -> bool {
    std::env::var(DISABLE_ENV)
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false)
}

fn call(op: Op, value: Option<&str>) -> Option<String> {
    if disabled() {
        return None;
    }

    #[cfg(target_os = "macos")]
    {
        let mut cmd = Command::new("security");
        match op {
            Op::Load => {
                cmd.args(["find-generic-password", "-s", SERVICE, "-a", ACCOUNT, "-w"]);
            }
            Op::Save => {
                cmd.args([
                    "add-generic-password",
                    "-s",
                    SERVICE,
                    "-a",
                    ACCOUNT,
                    "-w",
                    value?,
                    "-U",
                ]);
            }
            Op::Delete => {
                cmd.args(["delete-generic-password", "-s", SERVICE, "-a", ACCOUNT]);
            }
        }
        run(cmd, None)
    }

    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("cmdkey");
        match op {
            Op::Load => {
                let mut ps = Command::new("powershell");
                ps.args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    WINDOWS_READ_SCRIPT,
                ]);
                return run(ps, None);
            }
            Op::Save | Op::Delete => {
                let Some(args) = windows_cmdkey_args(op, value) else {
                    return None;
                };
                cmd.args(args);
            }
        }
        run(cmd, None)
    }

    #[cfg(target_os = "linux")]
    {
        let mut cmd = Command::new("secret-tool");
        match op {
            Op::Load => {
                cmd.args(["lookup", "service", SERVICE, "account", ACCOUNT]);
            }
            Op::Save => {
                cmd.args([
                    "store",
                    "--label=OpenSay master key",
                    "service",
                    SERVICE,
                    "account",
                    ACCOUNT,
                ]);
                return run(cmd, value);
            }
            Op::Delete => {
                cmd.args(["clear", "service", SERVICE, "account", ACCOUNT]);
            }
        }
        run(cmd, None)
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        let _ = (op, value);
        None
    }
}

/// cmdkey 的参数拼装。
///
/// 这段逻辑原先直接写在 `#[cfg(target_os = "windows")]` 分支里，用
/// `"/generic:" + SERVICE` 拼接——`&str + &str` 在 Windows 上根本编译不过
/// （E0369），而且只有 Windows 作业才会暴露，本地 macOS 永远跑不到那一段。
/// 挪到平台无关的位置后，所有平台都能编译这段代码并被单测覆盖。
// 非 Windows 平台只有测试用它，否则 clippy -D warnings 会报 dead_code。
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn windows_cmdkey_args(op: Op, value: Option<&str>) -> Option<Vec<String>> {
    match op {
        // Load 走 PowerShell 直接读凭据，不用 cmdkey。
        Op::Load => None,
        Op::Save => Some(vec![
            format!("/generic:{SERVICE}"),
            format!("/user:{ACCOUNT}"),
            format!("/pass:{}", value?),
        ]),
        Op::Delete => Some(vec![format!("/delete:{SERVICE}")]),
    }
}

fn run(mut cmd: Command, stdin_value: Option<&str>) -> Option<String> {
    cmd.stdin(if stdin_value.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    })
    .stdout(Stdio::piped())
    .stderr(Stdio::null());

    let mut child = cmd.spawn().ok()?;
    if let (Some(secret), Some(mut sink)) = (stdin_value, child.stdin.take()) {
        use std::io::Write;
        let _ = sink.write_all(secret.as_bytes());
    }
    let out = child.wait_with_output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

#[cfg(target_os = "windows")]
const WINDOWS_READ_SCRIPT: &str = r#"
$ErrorActionPreference='Stop'
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class OsKeychain {
  [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)]
  public struct CREDENTIAL {
    public int Flags; public int Type; public string TargetName; public string UserName;
    public IntPtr CredentialBlob; public int CredentialBlobSize; public int Persist;
    public int AttributeCount; public IntPtr Attributes; public IntPtr TargetAlias; public IntPtr Comment;
  }
  [DllImport("advapi32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
  public static extern bool CredRead(string target, int type, int flags, out IntPtr cred);
  [DllImport("advapi32.dll")]
  public static extern void CredFree(IntPtr cred);
}
'@
$p=[IntPtr]::Zero
if([OsKeychain]::CredRead('opensay-master-key',1,0,[ref]$p)){
  $c=[Runtime.InteropServices.Marshal]::PtrToStructure($p,[type][OsKeychain+CREDENTIAL])
  [Runtime.InteropServices.Marshal]::PtrToStringUni($c.CredentialBlob,[int]($c.CredentialBlobSize/2))
  [OsKeychain]::CredFree($p)
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_env_blocks_all_operations() {
        // 全局 env：本模块是 core 中唯一读写该变量的测试。
        std::env::set_var(DISABLE_ENV, "1");
        assert!(load().is_none());
        assert!(!save("probe"));
        assert!(!delete());
        std::env::remove_var(DISABLE_ENV);
    }

    #[test]
    fn windows_save_args_carry_service_account_and_secret() {
        let args = windows_cmdkey_args(Op::Save, Some("s3cret")).expect("save args");
        assert_eq!(args[0], format!("/generic:{SERVICE}"));
        assert_eq!(args[1], format!("/user:{ACCOUNT}"));
        assert_eq!(args[2], "/pass:s3cret");
    }

    #[test]
    fn windows_delete_args_target_service_only() {
        assert_eq!(
            windows_cmdkey_args(Op::Delete, None).expect("delete args"),
            vec![format!("/delete:{SERVICE}")]
        );
    }

    #[test]
    fn windows_save_without_secret_is_skipped() {
        assert!(windows_cmdkey_args(Op::Save, None).is_none());
    }

    #[test]
    fn windows_load_does_not_use_cmdkey() {
        assert!(windows_cmdkey_args(Op::Load, None).is_none());
    }
}
