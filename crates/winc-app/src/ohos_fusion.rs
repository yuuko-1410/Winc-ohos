//! HarmonyOS 终端默认连接的融合开发引擎/Linux 子系统配置。
//!
//! 配置保存在应用沙箱内的简单 key=value 文件里；SSH 使用系统 `/system/usr/bin/ssh`，
//! 宿主机 `/storage/Users/currentUser` 映射到子系统内的
//! `/mnt/linux_share/storage/Users/currentUser`。

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

/// 融合子系统默认 SSH 主机。
pub const DEFAULT_HOST: &str = "172.16.105.2";
/// 融合子系统默认 SSH 端口。
pub const DEFAULT_PORT: &str = "22";
/// 宿主机用户目录。
pub const HOST_HOME: &str = "/storage/Users/currentUser";
/// 子系统内宿主机用户目录的挂载位置。
pub const REMOTE_HOME: &str = "/mnt/linux_share/storage/Users/currentUser";

/// 终端配置。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FusionConfig {
    /// `ssh` 或 `local`。
    pub mode: String,
    /// SSH 主机名或 IP。
    pub host: String,
    /// SSH 端口。
    pub port: String,
    /// SSH 用户名。
    pub username: String,
    /// 记住的 SSH 密码；不记住时为空。
    pub password: String,
    /// SSH 连接成功后在项目目录执行的命令。
    pub run_on_connect: String,
}

impl FusionConfig {
    /// 是否为 SSH 融合终端。
    pub fn is_ssh(&self) -> bool {
        self.mode == "ssh"
    }

    /// 是否为本地终端。
    pub fn is_local(&self) -> bool {
        self.mode == "local"
    }

    /// 是否具备可用的 SSH 配置。
    pub fn usable(&self) -> bool {
        self.is_ssh() && !self.host.trim().is_empty() && !self.username.trim().is_empty()
    }

    /// 端口，空或非法时回退到默认 22。
    pub fn port_or_default(&self) -> String {
        self.port
            .trim()
            .parse::<u16>()
            .ok()
            .filter(|port| *port > 0)
            .map(|port| port.to_string())
            .unwrap_or_else(|| DEFAULT_PORT.to_owned())
    }

    /// 返回映射到子系统的目录路径。
    pub fn remote_dir(&self, local: &[u8]) -> String {
        let local = String::from_utf8_lossy(local);
        if let Some(rest) = local.strip_prefix(HOST_HOME) {
            format!("{REMOTE_HOME}{rest}")
        } else {
            REMOTE_HOME.to_owned()
        }
    }
}

static FILES_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);
static TESTING: AtomicBool = AtomicBool::new(false);
static CLIPBOARD_REQUEST: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();
static TEST_RESULT: Mutex<Option<(bool, String)>> = Mutex::new(None);

/// 安装请求 ArkTS 显示系统粘贴控件的回调。
pub fn set_clipboard_request(callback: Box<dyn Fn() + Send + Sync>) {
    let _ = CLIPBOARD_REQUEST.set(callback);
}

/// 请求 ArkTS 显示系统粘贴控件以临时获得剪贴板读取权限。
pub fn request_clipboard_paste() {
    if let Some(callback) = CLIPBOARD_REQUEST.get() {
        callback();
    }
}

/// 启动一次后台 SSH 连接测试；结果由 [`take_test_result`] 取走。
pub fn start_test(host: &str, port: &str, username: &str, password: &str) {
    if TESTING.swap(true, Ordering::AcqRel) {
        return;
    }
    let Some(known_hosts) = known_hosts_path() else {
        *TEST_RESULT.lock().unwrap_or_else(PoisonError::into_inner) =
            Some((false, "无法获取应用配置目录".to_owned()));
        TESTING.store(false, Ordering::Release);
        crate::ohos_wake();
        return;
    };
    let host = host.trim().to_owned();
    let port = port
        .trim()
        .parse::<u16>()
        .ok()
        .filter(|port| *port > 0)
        .unwrap_or(22);
    let username = if username.trim().is_empty() {
        "yuuko".to_owned()
    } else {
        username.trim().to_owned()
    };
    let password = password.to_owned();
    std::thread::spawn(move || {
        let result = winc_pty::helper::test_ssh_connection(
            &host,
            port,
            &username,
            &password,
            &known_hosts,
        );
        *TEST_RESULT.lock().unwrap_or_else(PoisonError::into_inner) = Some(result);
        TESTING.store(false, Ordering::Release);
        crate::ohos_wake();
    });
}

/// 是否有测试正在进行。
pub fn testing() -> bool {
    TESTING.load(Ordering::Acquire)
}

/// 取走后台连接测试的结果。
pub fn take_test_result() -> Option<(bool, String)> {
    TEST_RESULT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
}

/// 设置应用 files 目录。
pub fn set_files_dir(dir: &str) {
    if dir.is_empty() {
        return;
    }
    let mut slot = FILES_DIR.lock().unwrap_or_else(PoisonError::into_inner);
    *slot = Some(PathBuf::from(dir));
}

/// 返回配置文件路径。
pub fn config_path() -> Option<PathBuf> {
    FILES_DIR
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .map(|dir| dir.join("ohos-terminal.conf"))
}

/// 返回 SSH known_hosts 路径，并确保目录存在。
pub fn known_hosts_path() -> Option<PathBuf> {
    let dir = FILES_DIR
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()?
        .join("ssh");
    let _ = std::fs::create_dir_all(&dir);
    Some(dir.join("known_hosts"))
}

/// 设置终端配置并写入文件。
pub fn save(config: &FusionConfig) -> bool {
    let Some(path) = config_path() else {
        return false;
    };
    let content = format!(
        "mode={}\nhost={}\nport={}\nusername={}\npassword={}\nrun_on_connect={}\n",
        escape(&config.mode),
        escape(&config.host),
        escape(&config.port),
        escape(&config.username),
        escape(&config.password),
        escape(&config.run_on_connect),
    );
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::write(&path, content).is_err() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    let _ = known_hosts_path();
    true
}

/// 读取终端配置；配置不存在或无法解析时返回 `None`。
pub fn load() -> Option<FusionConfig> {
    let path = config_path()?;
    let content = std::fs::read_to_string(path).ok()?;
    let mut config = FusionConfig::default();
    for line in content.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = unescape(value);
        match key {
            "mode" => config.mode = value,
            "host" => config.host = value,
            "port" => config.port = value,
            "username" => config.username = value,
            "password" => config.password = value,
            "run_on_connect" => config.run_on_connect = value,
            _ => {}
        }
    }
    if config.host.is_empty() {
        config.host = DEFAULT_HOST.to_owned();
    }
    if config.port.is_empty() {
        config.port = DEFAULT_PORT.to_owned();
    }
    (!config.mode.is_empty()).then_some(config)
}

/// 当前是否已有可用的融合开发引擎 SSH 配置。
///
/// 不再提供本地 PTY 终端，必须配置可用的 SSH 连接。
pub fn configured() -> Option<FusionConfig> {
    let config = load()?;
    config.usable().then_some(config)
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'%' => out.push_str("%25"),
            b'\n' => out.push_str("%0A"),
            b'\r' => out.push_str("%0D"),
            _ => out.push(byte as char),
        }
    }
    out
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len()
            && let Ok(value) = u8::from_str_radix(&text[i + 1..i + 3], 16)
        {
            out.push(value as char);
            i += 3;
            continue;
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out
}
