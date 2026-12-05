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
        return run(cmd, None);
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
            Op::Save => {
                let pass = format!("/pass:{}", value?);
                cmd.args(["/generic:" + SERVICE, "/user:" + ACCOUNT, &pass]);
            }
            Op::Delete => {
                cmd.args(["/delete:" + SERVICE]);
            }
        }
        return run(cmd, None);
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
        return run(cmd, None);
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        let _ = (op, value);
        None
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
}
