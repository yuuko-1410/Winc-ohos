//! SSH client backend for HarmonyOS using a pure-Rust SSH library.
//!
//! The terminal helper runs this client in-process and bridges it to the normal terminal
//! protocol over a socketpair; no `/system/usr/bin/ssh` process is launched.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::time::{Duration, Instant};

use russh::ChannelMsg;
use russh::client::Msg;
use russh::keys::PublicKeyOrCertificate;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};


pub(super) enum Command {
    Resize { cols: u32, rows: u32 },
    Close,
}

/// Result of a non-interactive command run over the SSH connection.
pub(super) struct ExecOutput {
    pub(super) code: Option<i32>,
    pub(super) stdout: Vec<u8>,
    pub(super) stderr: Vec<u8>,
    pub(super) timed_out: bool,
    pub(super) cancelled: bool,
    pub(super) too_large: bool,
}

struct ExitState {
    done: AtomicBool,
    code: AtomicI32,
}

pub(super) struct RemoteHandle {
    tx: UnboundedSender<Command>,
    exit: Arc<ExitState>,
}

impl RemoteHandle {
    pub(super) fn resize(&self, cols: u16, rows: u16) {
        let _ = self.tx.send(Command::Resize {
            cols: u32::from(cols),
            rows: u32::from(rows),
        });
    }

    pub(super) fn close(&self) {
        let _ = self.tx.send(Command::Close);
    }

    pub(super) fn exit(&self) -> Option<i32> {
        self.exit
            .done
            .load(Ordering::Acquire)
            .then(|| self.exit.code.load(Ordering::Relaxed))
    }
}

#[derive(Clone)]
struct Handler {
    host: String,
    port: u16,
    known_hosts: PathBuf,
}

impl russh::client::Handler for Handler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let key = server_public_key.public_key();
        match russh::keys::check_known_hosts_path(&self.host, self.port, &key, &self.known_hosts) {
            Ok(true) => Ok(true),
            Ok(false) => {
                russh::keys::known_hosts::learn_known_hosts_path(
                    &self.host,
                    self.port,
                    &key,
                    &self.known_hosts,
                )?;
                Ok(true)
            }
            Err(russh::keys::Error::KeyChanged { .. }) => Ok(false),
            Err(error) => Err(error.into()),
        }
    }
}

async fn connect(
    host: &str,
    port: u16,
    user: &str,
    password: &str,
    known_hosts: &Path,
) -> Result<russh::client::Handle<Handler>, String> {
    let config = Arc::new(russh::client::Config {
        nodelay: true,
        ..Default::default()
    });
    let handler = Handler {
        host: host.to_owned(),
        port,
        known_hosts: known_hosts.to_owned(),
    };
    let connect = russh::client::connect(config, (host, port), handler);
    let mut handle = tokio::time::timeout(Duration::from_secs(10), connect)
        .await
        .map_err(|_| "连接超时：请检查 IP 地址与网络".to_owned())?
        .map_err(describe_error)?;
    if password.is_empty() {
        return Err("未设置 SSH 密码，请在设置中填写密码".to_owned());
    }
    let auth = handle
        .authenticate_password(user, password)
        .await
        .map_err(describe_error)?;
    if !auth.success() {
        return Err("认证失败：请检查用户名和密码".to_owned());
    }
    Ok(handle)
}

fn describe_error(error: russh::Error) -> String {
    let text = error.to_string();
    let lower = text.to_ascii_lowercase();
    if lower.contains("key changed") || lower.contains("unknown key") {
        "主机密钥校验失败：服务器密钥已变化，请清理 known_hosts 后重试".to_owned()
    } else if lower.contains("connection refused") || lower.contains("refused") {
        "连接被拒绝：请确认融合开发引擎已启动且 SSH 服务可用".to_owned()
    } else if lower.contains("timed out") || lower.contains("timeout") {
        "连接超时：请检查 IP 地址与网络".to_owned()
    } else if lower.contains("no route")
        || lower.contains("unreachable")
        || lower.contains("could not resolve")
        || lower.contains("failed to lookup")
    {
        "无法到达主机：请检查 IP 地址".to_owned()
    } else if lower.contains("auth") || lower.contains("permission") {
        "认证失败：请检查用户名和密码".to_owned()
    } else {
        format!("连接失败：{text}")
    }
}

/// Starts a remote SSH-backed terminal. Returns the helper-side socket and the control handle.
pub(super) fn spawn(
    host: &str,
    port: u16,
    user: &str,
    password: &str,
    known_hosts: &Path,
    command: &str,
    cols: u16,
    rows: u16,
) -> io::Result<(std::os::fd::OwnedFd, RemoteHandle)> {
    let (local, worker) = std::os::unix::net::UnixStream::pair()?;
    local.set_nonblocking(true)?;
    worker.set_nonblocking(true)?;
    let local_fd = std::os::fd::OwnedFd::from(local);
    let (tx, rx) = unbounded_channel();
    let exit = Arc::new(ExitState {
        done: AtomicBool::new(false),
        code: AtomicI32::new(0),
    });
    let handle = RemoteHandle {
        tx,
        exit: Arc::clone(&exit),
    };
    let host = host.to_owned();
    let user = user.to_owned();
    let password = password.to_owned();
    let known_hosts = known_hosts.to_owned();
    let command = command.to_owned();
    std::thread::Builder::new()
        .name("winc-ssh".to_owned())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            let code = match runtime {
                Ok(runtime) => runtime.block_on(async move {
                    let worker = match UnixStream::from_std(worker) {
                        Ok(worker) => worker,
                        Err(error) => {
                            return 255;
                        }
                    };
                    let code = run_worker(
                        &host,
                        port,
                        &user,
                        &password,
                        &known_hosts,
                        &command,
                        cols,
                        rows,
                        worker,
                        rx,
                    )
                    .await;
                    code
                }),
                Err(_) => 255,
            };
            exit.code.store(code, Ordering::Relaxed);
            exit.done.store(true, Ordering::Release);
        })?;
    Ok((local_fd, handle))
}

#[allow(clippy::too_many_arguments)]
async fn run_worker(
    host: &str,
    port: u16,
    user: &str,
    password: &str,
    known_hosts: &Path,
    command: &str,
    cols: u16,
    rows: u16,
    mut local: UnixStream,
    rx: UnboundedReceiver<Command>,
) -> i32 {
    let handle = match connect(host, port, user, password, known_hosts).await {
        Ok(handle) => handle,
        Err(message) => {
            let _ = local
                .write_all(format!("\r\n\x1b[31m{message}\x1b[0m\r\n").as_bytes())
                .await;
            let _ = local.shutdown().await;
            return 255;
        }
    };
    match run_session(handle, command, cols, rows, &mut local, rx).await {
        Ok(code) => {
            let _ = local.shutdown().await;
            code
        }
        Err(message) => {
            let _ = local
                .write_all(format!("\r\n\x1b[31m{message}\x1b[0m\r\n").as_bytes())
                .await;
            let _ = local.shutdown().await;
            255
        }
    }
}

async fn run_session(
    handle: russh::client::Handle<Handler>,
    command: &str,
    cols: u16,
    rows: u16,
    local: &mut UnixStream,
    mut rx: UnboundedReceiver<Command>,
) -> Result<i32, String> {
    let channel = handle
        .channel_open_session()
        .await
        .map_err(describe_error)?;
    channel
        .request_pty(
            false,
            "xterm-256color",
            u32::from(cols),
            u32::from(rows),
            0,
            0,
            &[],
        )
        .await
        .map_err(describe_error)?;
    channel
        .exec(false, command.as_bytes().to_vec())
        .await
        .map_err(describe_error)?;
    let (mut read_half, write_half) = channel.split();
    let mut buf = vec![0u8; 8192];
    let mut code = 0i32;
    loop {
        tokio::select! {
            message = read_half.wait() => {
                match message {
                    Some(ChannelMsg::Data { data }) => {
                        if local.write_all(&data).await.is_err() {
                            break;
                        }
                    }
                    Some(ChannelMsg::ExtendedData { data, .. }) => {
                        if local.write_all(&data).await.is_err() {
                            break;
                        }
                    }
                    Some(ChannelMsg::ExitStatus { exit_status }) => {
                        code = exit_status as i32;
                    }
                    Some(ChannelMsg::Close) | None => break,
                    Some(ChannelMsg::Eof) => {}
                    _ => {}
                }
            }
            read = local.read(&mut buf) => {
                match read {
                    Ok(0) => {
                        let _ = write_half.close().await;
                        break;
                    }
                    Ok(n) => {
                        if write_half.data_bytes(buf[..n].to_vec()).await.is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
            command = rx.recv() => {
                match command {
                    Some(Command::Resize { cols, rows }) => {
                        let _ = write_half.window_change(cols, rows, 0, 0).await;
                    }
                    Some(Command::Close) | None => {
                        let _ = write_half.close().await;
                        break;
                    }
                }
            }
        }
    }
    let _ = write_half.close().await;
    Ok(code)
}

/// Tests an SSH connection and password authentication, returning a user-facing message.
pub(super) fn test_connection(
    host: &str,
    port: u16,
    user: &str,
    password: &str,
    known_hosts: &Path,
) -> (bool, String) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    let Ok(runtime) = runtime else {
        return (false, "无法启动 SSH 测试".to_owned());
    };
    let result = runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(12), async {
            let handle = connect(host, port, user, password, known_hosts).await?;
            let mut channel = handle
                .channel_open_session()
                .await
                .map_err(describe_error)?;
            channel
                .exec(true, b"printf 'WINC_SSH_OK\\n'".to_vec())
                .await
                .map_err(describe_error)?;
            let mut output = Vec::new();
            loop {
                match channel.wait().await {
                    Some(ChannelMsg::Data { data }) => {
                        output.extend_from_slice(&data);
                        if String::from_utf8_lossy(&output).contains("WINC_SSH_OK") {
                            let _ = handle
                                .disconnect(russh::Disconnect::ByApplication, "", "en")
                                .await;
                            return Ok("连接成功".to_owned());
                        }
                    }
                    Some(ChannelMsg::ExtendedData { data, .. }) => {
                        output.extend_from_slice(&data);
                    }
                    Some(ChannelMsg::Close) | None => break,
                    _ => {}
                }
            }
            let text = String::from_utf8_lossy(&output);
            let tail = text.trim().lines().rev().find(|line| !line.trim().is_empty());
            Err(match tail {
                Some(line) => format!(
                    "连接失败：{}",
                    line.trim().chars().take(120).collect::<String>()
                ),
                None => "连接失败：未收到服务器响应".to_owned(),
            })
        })
        .await
    });
    let outcome = match result {
        Ok(Ok(message)) => (true, message),
        Ok(Err(message)) => (false, message),
        Err(_) => (false, "连接超时：请检查 IP 地址与网络".to_owned()),
    };
    outcome
}

#[derive(Clone, PartialEq, Eq)]
struct ConnectionKey {
    host: String,
    port: u16,
    user: String,
    password: String,
    known_hosts: PathBuf,
}

struct ExecJob {
    key: ConnectionKey,
    command: String,
    stdin: Vec<u8>,
    timeout: Duration,
    cancelled: Arc<dyn Fn() -> bool + Send + Sync>,
    stdout_limit: usize,
    stderr_limit: usize,
    reply: mpsc::SyncSender<Result<ExecOutput, String>>,
}

struct ExecPool {
    jobs: mpsc::Sender<ExecJob>,
}

static EXEC_POOL: OnceLock<ExecPool> = OnceLock::new();

const EXEC_WORKERS: usize = 4;

fn exec_pool() -> &'static ExecPool {
    EXEC_POOL.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<ExecJob>();
        let rx = Arc::new(Mutex::new(rx));
        for index in 0..EXEC_WORKERS {
            let rx = Arc::clone(&rx);
            let _ = std::thread::Builder::new()
                .name(format!("winc-ssh-exec-{index}"))
                .spawn(move || exec_worker(rx));
        }
        ExecPool { jobs: tx }
    })
}

fn exec_worker(rx: Arc<Mutex<mpsc::Receiver<ExecJob>>>) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    let mut connected: Option<(ConnectionKey, russh::client::Handle<Handler>)> = None;
    loop {
        let job = {
            let guard = rx.lock().unwrap_or_else(|e| e.into_inner());
            match guard.recv() {
                Ok(job) => job,
                Err(_) => return,
            }
        };
        if (job.cancelled)() {
            let _ = job.reply.send(Ok(ExecOutput {
                code: None,
                stdout: Vec::new(),
                stderr: Vec::new(),
                timed_out: false,
                cancelled: true,
                too_large: false,
            }));
            continue;
        }
        let result = match &runtime {
            Ok(runtime) => runtime.block_on(run_exec_job(&mut connected, &job)),
            Err(error) => Err(format!("无法启动 SSH 运行时：{error}")),
        };
        let _ = job.reply.send(result);
    }
}

async fn run_exec_job(
    connected: &mut Option<(ConnectionKey, russh::client::Handle<Handler>)>,
    job: &ExecJob,
) -> Result<ExecOutput, String> {
    let mut retried = false;
    loop {
        let need_connect = connected
            .as_ref()
            .is_none_or(|(key, handle)| *key != job.key || handle.is_closed());
        if need_connect {
            let key = &job.key;
            let handle = connect(
                &key.host,
                key.port,
                &key.user,
                &key.password,
                &key.known_hosts,
            )
            .await?;
            *connected = Some((job.key.clone(), handle));
        }
        let handle = &connected.as_ref().expect("connected").1;
        match run_command_on(handle, job).await {
            Ok(output) => return Ok(output),
            Err(error) => {
                *connected = None;
                if retried {
                    return Err(error);
                }
                retried = true;
            }
        }
    }
}

async fn run_command_on(
    handle: &russh::client::Handle<Handler>,
    job: &ExecJob,
) -> Result<ExecOutput, String> {
    let channel = handle
        .channel_open_session()
        .await
        .map_err(describe_error)?;
    channel
        .exec(true, job.command.as_bytes().to_vec())
        .await
        .map_err(describe_error)?;
    let (mut read_half, write_half) = channel.split();
    if !job.stdin.is_empty() {
        let _ = write_half.data_bytes(job.stdin.clone()).await;
    }
    let _ = write_half.eof().await;
    let deadline = Instant::now() + job.timeout;
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let mut code = None;
    let mut timed_out = false;
    let mut cancelled_flag = false;
    let mut too_large = false;
    loop {
        if (job.cancelled)() {
            cancelled_flag = true;
            let _ = write_half.close().await;
            break;
        }
        let now = Instant::now();
        if now >= deadline {
            timed_out = true;
            let _ = write_half.close().await;
            break;
        }
        let wait = (deadline - now).min(Duration::from_millis(50));
        match tokio::time::timeout(wait, read_half.wait()).await {
            Err(_) => continue,
            Ok(Some(ChannelMsg::Data { data })) => {
                if stdout.len() + data.len() > job.stdout_limit {
                    too_large = true;
                    let _ = write_half.close().await;
                    break;
                }
                stdout.extend_from_slice(&data);
            }
            Ok(Some(ChannelMsg::ExtendedData { data, .. })) => {
                if stderr.len() + data.len() > job.stderr_limit {
                    too_large = true;
                    let _ = write_half.close().await;
                    break;
                }
                stderr.extend_from_slice(&data);
            }
            Ok(Some(ChannelMsg::ExitStatus { exit_status })) => {
                code = Some(exit_status as i32);
            }
            Ok(Some(ChannelMsg::Close)) | Ok(None) => break,
            Ok(Some(ChannelMsg::Eof)) => {}
            Ok(Some(_)) => {}
        }
    }
    let _ = write_half.close().await;
    Ok(ExecOutput {
        code,
        stdout,
        stderr,
        timed_out,
        cancelled: cancelled_flag,
        too_large,
    })
}

/// Runs a command on the SSH host and captures stdout/stderr without allocating a PTY.
///
/// Commands are multiplexed over a small pool of persistent SSH connections so Git status
/// refreshes and repeated commands do not pay for a new SSH handshake every time.
/// `cancelled` is polled while waiting; `timeout` bounds the time after connection setup.
/// Output exceeding `stdout_limit` / `stderr_limit` is reported as `too_large`.
#[allow(clippy::too_many_arguments)]
pub(super) fn exec_command(
    host: &str,
    port: u16,
    user: &str,
    password: &str,
    known_hosts: &Path,
    command: &str,
    stdin: &[u8],
    timeout: Duration,
    cancelled: Arc<dyn Fn() -> bool + Send + Sync>,
    stdout_limit: usize,
    stderr_limit: usize,
) -> Result<ExecOutput, String> {
    let (reply, waited) = mpsc::sync_channel(1);
    let job = ExecJob {
        key: ConnectionKey {
            host: host.to_owned(),
            port,
            user: user.to_owned(),
            password: password.to_owned(),
            known_hosts: known_hosts.to_owned(),
        },
        command: command.to_owned(),
        stdin: stdin.to_vec(),
        timeout,
        cancelled,
        stdout_limit,
        stderr_limit,
        reply,
    };
    exec_pool()
        .jobs
        .send(job)
        .map_err(|_| "SSH 执行器未启动".to_owned())?;
    waited
        .recv()
        .map_err(|_| "SSH 执行器已退出".to_owned())?
}

#[allow(dead_code)]
fn _keep_msg_type(_: Msg) {}
