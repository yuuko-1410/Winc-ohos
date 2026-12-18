//! HarmonyOS Git runner: execute `git` in the fusion development engine over the
//! pure-Rust SSH connection instead of trying to spawn a local process in the app sandbox.

use std::ffi::OsString;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use winc_editor::shell::{
    Cancel, OhosCommand, OhosError, OhosErrorKind, OhosOutput, set_ohos_runner,
};

use crate::ohos_fusion::{HOST_HOME, REMOTE_HOME};

/// Install the process runner used by `winc-editor` for HarmonyOS Git commands.
pub(crate) fn install() {
    static ONCE: OnceLock<()> = OnceLock::new();
    if ONCE.set(()).is_err() {
        return;
    }
    set_ohos_runner(Arc::new(run));
}

fn run(
    request: &OhosCommand,
    timeout: Duration,
    cancel: Cancel,
    limits: [usize; 2],
) -> Result<OhosOutput, OhosError> {
    let config = crate::ohos_fusion::load().ok_or_else(|| {
        OhosError::new(
            OhosErrorKind::Spawn,
            "未配置融合开发引擎：请先在 Winc 设置中填写 SSH 连接信息",
        )
    })?;
    if !config.usable() {
        return Err(OhosError::new(
            OhosErrorKind::Spawn,
            "融合开发引擎 SSH 配置不完整，请先在 Winc 设置中填写主机和用户名",
        ));
    }
    if config.password.is_empty() {
        return Err(OhosError::new(
            OhosErrorKind::Spawn,
            "请先在 Winc 设置中填写融合开发引擎 SSH 密码",
        ));
    }
    let port = config
        .port_or_default()
        .parse::<u16>()
        .map_err(|_| OhosError::new(OhosErrorKind::Spawn, "融合开发引擎端口无效"))?;
    let known_hosts = crate::ohos_fusion::known_hosts_path().ok_or_else(|| {
        OhosError::new(OhosErrorKind::Spawn, "无法确定 SSH known_hosts 路径")
    })?;
    let cwd = request.cwd.as_deref().ok_or_else(|| {
        OhosError::new(OhosErrorKind::Spawn, "Git 命令缺少工作目录")
    })?;
    let remote_cwd = map_local_path(cwd)?;
    let mut env_args: Vec<String> = Vec::new();
    let mut unsets: Vec<String> = Vec::new();
    for (name, value) in &request.env {
        let name = name.to_string_lossy().into_owned();
        if name == "WINC_OHOS_GIT_SSH" || !valid_env_name(&name) {
            continue;
        }
        match value {
            Some(value) => {
                let value = value.to_string_lossy().into_owned();
                if !keep_env(&name, &value) {
                    continue;
                }
                let mapped = map_path_text(&value);
                env_args.push(format!("{name}={mapped}"));
            }
            None => unsets.push(name),
        }
    }
    let mut command = String::from("cd -- ");
    command.push_str(&shell_quote(&remote_cwd));
    command.push_str(" && env");
    for name in unsets {
        if valid_env_name(&name) {
            command.push_str(" -u ");
            command.push_str(&shell_quote(&name));
        }
    }
    for item in env_args {
        command.push(' ');
        command.push_str(&shell_quote(&item));
    }
    command.push(' ');
    command.push_str(&shell_quote(&request.program.to_string_lossy()));
    for arg in &request.args {
        command.push(' ');
        command.push_str(&shell_quote(&map_path_text(&arg.to_string_lossy())));
    }

    let cancelled: Arc<dyn Fn() -> bool + Send + Sync> = Arc::new(move || cancel.is_cancelled());
    let was_cancelled = Arc::clone(&cancelled);
    let output = winc_pty::helper::exec_ohos_ssh_command(
        &config.host,
        port,
        &config.username,
        &config.password,
        &known_hosts,
        &command,
        &request.input,
        timeout,
        cancelled,
        limits[0],
        limits[1],
    )
    .map_err(|message| {
        let kind = if was_cancelled() {
            OhosErrorKind::Cancelled
        } else {
            OhosErrorKind::Spawn
        };
        OhosError::new(kind, message)
    })?;
    if output.cancelled {
        return Err(OhosError::new(OhosErrorKind::Cancelled, "Git 命令已取消"));
    }
    if output.timed_out {
        return Err(OhosError::new(OhosErrorKind::Timeout, "Git 命令超时"));
    }
    if output.too_large {
        return Err(OhosError::new(OhosErrorKind::TooLarge, "Git 输出过大"));
    }
    let stdout = if output_paths(&request.args) {
        replace_bytes(&output.stdout, REMOTE_HOME.as_bytes(), HOST_HOME.as_bytes())
    } else {
        output.stdout
    };
    Ok(OhosOutput {
        code: output.code,
        stdout,
        stderr: output.stderr,
    })
}

fn map_local_path(path: &std::path::Path) -> Result<String, OhosError> {
    let text = path.to_string_lossy();
    if text == HOST_HOME {
        return Ok(REMOTE_HOME.to_owned());
    }
    if let Some(rest) = text.strip_prefix(HOST_HOME)
        && rest.starts_with('/')
    {
        return Ok(format!("{REMOTE_HOME}{rest}"));
    }
    Err(OhosError::new(
        OhosErrorKind::Spawn,
        format!("融合开发引擎 Git 目前只能访问 {HOST_HOME} 下的仓库：{text}"),
    ))
}

fn map_path_text(text: &str) -> String {
    if text == HOST_HOME {
        return REMOTE_HOME.to_owned();
    }
    let origin = format!("{HOST_HOME}/");
    let target = format!("{REMOTE_HOME}/");
    text.replace(&origin, &target)
}

fn valid_env_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn keep_env(name: &str, value: &str) -> bool {
    match name {
        "WINC_OHOS_GIT_SSH" | "WINC_GIT_ASKPASS" | "SSH_ASKPASS_REQUIRE" => false,
        "GIT_ASKPASS" | "SSH_ASKPASS" => value == "false" || value == ":",
        _ => true,
    }
}

fn shell_quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('\'');
    for ch in text.chars() {
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

fn output_paths(args: &[OsString]) -> bool {
    let args: Vec<String> = args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
    let mut at = 0;
    while at < args.len() {
        if args[at] == "-c" {
            at += 2;
            continue;
        }
        if args[at].starts_with('-') {
            at += 1;
            continue;
        }
        break;
    }
    let subcommand = args.get(at).map(String::as_str).unwrap_or("");
    match subcommand {
        "worktree" => args.iter().any(|a| a == "list"),
        "rev-parse" => args.iter().any(|a| {
            a == "--show-toplevel"
                || a == "--git-common-dir"
                || a == "--git-path"
                || a.starts_with("--path-format")
        }),
        "config" => args.iter().any(|a| a == "--path"),
        _ => false,
    }
}

fn replace_bytes(input: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    if from.is_empty() || !input.windows(from.len()).any(|w| w == from) {
        return input.to_vec();
    }
    let mut out = Vec::with_capacity(input.len());
    let mut at = 0;
    while at < input.len() {
        if input[at..].starts_with(from) {
            out.extend_from_slice(to);
            at += from.len();
        } else {
            out.push(input[at]);
            at += 1;
        }
    }
    out
}
