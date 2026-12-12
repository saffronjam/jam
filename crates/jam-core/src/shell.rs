//! Shell-owned foreground jobs. The private ticket lives for one PTY generation.
//! A helper can claim it only once, after the interactive shell's startup hooks.
use anyhow::{Context, Result, bail, ensure};
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use serde::{Deserialize, Serialize};
use std::{
    ffi::{OsStr, OsString},
    fs,
    io::ErrorKind,
    os::unix::{
        ffi::{OsStrExt, OsStringExt},
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

const STARTUP_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Serialize, Deserialize)]
pub(crate) enum Job {
    Prompt,
    Agent { id: String, shell_owned: bool },
    Editor(PathBuf),
    Environment,
}

fn login_shell() -> PathBuf {
    std::env::var_os("SHELL")
        .unwrap_or_else(|| "/bin/sh".into())
        .into()
}

fn supports_login(shell: &Path) -> bool {
    matches!(
        shell.file_name().and_then(OsStr::to_str),
        Some("bash" | "zsh" | "fish" | "sh" | "dash")
    )
}

pub(crate) fn return_to_prompt() -> Result<()> {
    use std::os::unix::process::CommandExt;
    let shell = login_shell();
    let mut command = Command::new(&shell);
    if supports_login(&shell) {
        command.arg("-l");
    }
    Err(command.exec()).context("Could not start login shell")
}

pub(crate) struct Handoff {
    _dir: tempfile::TempDir,
    listener: UnixListener,
    job: Job,
    deadline: Instant,
    description: String,
}

impl Handoff {
    pub fn command(job: Job, cwd: &Path) -> Result<(CommandBuilder, Option<Self>)> {
        let shell = login_shell();
        let kind = shell.file_name().and_then(OsStr::to_str).unwrap_or("");
        let mut cmd = CommandBuilder::new(&shell);
        cmd.cwd(cwd);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("TERM_PROGRAM", "Jam");
        // The daemon may itself have started from a different terminal or agent.
        for key in [
            "TERM_PROGRAM_VERSION",
            "HERDR_PANE_ID",
            "CODEX_THREAD_ID",
            "CLAUDECODE",
            "JAM_AGENT_ID",
            "JAM_AGENT_RUN_ID",
        ] {
            cmd.env_remove(key);
        }
        if let Ok(cli) = crate::cli_path()
            && let Some(bin) = cli.parent()
        {
            cmd.env("JAM_SKILL_PATH", bin.join("SKILL.md"));
            let path = std::env::var_os("PATH").unwrap_or_default();
            cmd.env(
                "PATH",
                std::env::join_paths(
                    std::iter::once(bin.to_owned()).chain(std::env::split_paths(&path)),
                )?,
            );
        }
        let known = supports_login(&shell);
        if matches!(job, Job::Prompt) {
            if known {
                cmd.arg("-l");
            }
            return Ok((cmd, None));
        }
        ensure!(
            known,
            "Cannot start an automatic job in {}: unsupported shell {}. Open a terminal or select bash, zsh, fish or sh.",
            cwd.display(),
            shell.display()
        );
        // Keep Unix socket names short even with a long TMPDIR on Darwin.
        let dir = tempfile::Builder::new()
            .prefix("jam-shell-")
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in("/tmp")?;
        let root = dir.path();
        let returns = matches!(
            job,
            Job::Editor(_)
                | Job::Agent {
                    shell_owned: true,
                    ..
                }
        );
        let listener = UnixListener::bind(root.join("launch"))?;
        listener.set_nonblocking(true)?;
        cmd.env("JAM_SHELL_HELPER", crate::cli_path()?);
        cmd.env("JAM_SHELL_HANDOFF", root);
        cmd.env("JAM_SHELL_RETURN", if returns { "1" } else { "0" });
        fs::write(root.join("dispatch"), include_str!("shell/dispatch.sh"))?;
        match kind {
            "bash" => {
                fs::write(root.join("bash-init"), include_str!("shell/bash-init.bash"))?;
                if let Some(value) = std::env::var_os("PROMPT_COMMAND") {
                    cmd.env("JAM_PREVIOUS_PROMPT", value);
                }
                cmd.args(["--noprofile", "-il"]);
                cmd.env(
                    "PROMPT_COMMAND",
                    "builtin source \"$JAM_SHELL_HANDOFF/bash-init\"",
                );
            }
            "zsh" => {
                if let Some(value) = std::env::var_os("ZDOTDIR") {
                    cmd.env("JAM_ZDOTDIR_SET", "1");
                    cmd.env("JAM_ZDOTDIR", value);
                }
                for name in [".zshenv", ".zprofile", ".zshrc", ".zlogin"] {
                    fs::write(
                        root.join(name),
                        format!("__jam_rc={name}\n{}", include_str!("shell/zsh-startup.zsh")),
                    )?;
                }
                cmd.env("ZDOTDIR", root);
                cmd.arg("-il");
            }
            "fish" => {
                cmd.args(["-il", "-C", include_str!("shell/fish-init.fish")]);
            }
            _ => {
                fs::write(root.join("sh-init"), include_str!("shell/sh-init.sh"))?;
                if let Some(value) = std::env::var_os("ENV") {
                    cmd.env("JAM_PREVIOUS_ENV", value);
                }
                cmd.env("ENV", root.join("sh-init"));
                cmd.arg("-il");
            }
        }
        Ok((
            cmd,
            Some(Self {
                _dir: dir,
                listener,
                job,
                deadline: Instant::now() + STARTUP_TIMEOUT,
                description: format!("{} in {}", shell.display(), cwd.display()),
            }),
        ))
    }

    /// The pane actor owns the listener. Closing the pane or finishing the
    /// handoff drops it, so a delayed helper cannot claim an old generation.
    fn accept(&self, exited: bool) -> Result<Option<UnixStream>> {
        ensure!(
            !exited && Instant::now() < self.deadline,
            "Shell {} {} before the foreground job handoff",
            self.description,
            if exited { "exited" } else { "timed out" }
        );
        match self.listener.accept() {
            Ok((mut stream, _)) => {
                stream.set_nonblocking(false)?;
                // Set both timeouts before the helper can answer and close.
                stream.set_read_timeout(Some(Duration::from_secs(2)))?;
                stream.set_write_timeout(Some(Duration::from_secs(2)))?;
                crate::write_frame(&mut stream, &self.job)?;
                Ok(Some(stream))
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => Ok(None),
            Err(error) => Err(error.into()),
        }
    }
    pub fn delivered(&self, exited: bool) -> Result<bool> {
        Ok(self.accept(exited)?.is_some())
    }
}

// The shell and its foreground group can both observe Ctrl-C. Wait for the
// provider's actual exit, detach the session, then return to the original shell.
// Caught dispositions revert to default when the child execs.
fn wait_foreground(command: &mut Command) -> Result<i32> {
    use std::os::unix::process::ExitStatusExt;
    extern "C" fn caught(_: libc::c_int) {}
    for signal in [libc::SIGINT, libc::SIGQUIT] {
        let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
        action.sa_sigaction = caught as *const () as usize;
        action.sa_flags = libc::SA_RESTART;
        if unsafe { libc::sigaction(signal, &action, std::ptr::null_mut()) } != 0 {
            return Err(std::io::Error::last_os_error().into());
        }
    }
    let mut tty = std::mem::MaybeUninit::uninit();
    let saved = unsafe { libc::tcgetattr(libc::STDIN_FILENO, tty.as_mut_ptr()) == 0 };
    let status = command.status();
    if saved && unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, tty.as_ptr()) } < 0 {
        return Err(std::io::Error::last_os_error())
            .context("Could not restore the foreground terminal");
    }
    let status = status?;
    Ok(status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or_default()))
}

pub fn foreground(dir: &Path) -> Result<()> {
    use rustix::net::{AddressFamily, SocketAddrUnix, SocketType};
    use std::os::unix::fs::MetadataExt;
    let metadata = fs::symlink_metadata(dir)?;
    ensure!(
        metadata.is_dir()
            && metadata.uid() == unsafe { libc::geteuid() }
            && metadata.mode() & 0o077 == 0,
        "Invalid shell handoff directory"
    );
    // The daemon may send the job and close as soon as we connect. Darwin
    // rejects socket options on that closed peer even with a complete job buffered.
    let address = SocketAddrUnix::new(dir.join("launch"))?;
    let socket = rustix::net::socket(AddressFamily::UNIX, SocketType::STREAM, None)?;
    rustix::io::fcntl_setfd(&socket, rustix::io::FdFlags::CLOEXEC)?;
    let mut stream = UnixStream::from(socket);
    stream.set_read_timeout(Some(STARTUP_TIMEOUT))?;
    rustix::net::connect(&stream, &address).context("Shell handoff expired or already claimed")?;
    let job = crate::read_frame(&mut stream)?;
    match job {
        Job::Agent {
            id,
            shell_owned: false,
        } => {
            drop(stream);
            crate::coordination::run(&id)
        }
        Job::Agent {
            id,
            shell_owned: true,
        } => {
            drop(stream);
            let mut runner = Command::new(crate::cli_path()?);
            runner.args(["coordinate", "run", &id]);
            let status = wait_foreground(&mut runner)?;
            if !crate::coordination::finish_shell_agent(&id, status)? {
                std::process::exit(if status == 0 { 1 } else { status });
            }
            Ok(())
        }
        Job::Editor(path) => {
            drop(stream);
            wait_foreground(&mut crate::file_preview::editor_command(&path)?)?;
            Ok(())
        }
        Job::Environment => {
            let values: Vec<_> = std::env::vars_os()
                .map(|(k, v)| (k.into_vec(), v.into_vec()))
                .collect();
            crate::write_frame(&mut stream, &values)
        }
        Job::Prompt => bail!("Unexpected prompt handoff"),
    }
}

/// A headless provider uses ordinary pipes for its protocol. Only shell startup
/// gets the private terminal. Exported values travel in memory via a private socket.
pub(crate) struct Environment(Vec<(OsString, OsString)>, PathBuf);
impl Environment {
    pub fn current() -> Result<Self> {
        Ok(Self(
            std::env::vars_os().collect(),
            std::env::current_dir()?,
        ))
    }
    pub fn workspace(cwd: &Path) -> Result<Self> {
        let (cmd, handoff) = Handoff::command(Job::Environment, cwd)?;
        let handoff = handoff.context("Missing environment handoff")?;
        let pair = native_pty_system().openpty(PtySize::default())?;
        // Drain startup banners without keeping a reader thread (and PTY)
        // alive when a profile hangs or leaves a background child behind.
        use std::io::Read;
        let fd = pair
            .master
            .as_raw_fd()
            .context("Missing shell terminal descriptor")?;
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let mut reader = pair.master.try_clone_reader()?;
        let mut child = pair.slave.spawn_command(cmd)?;
        drop(pair.slave);
        let result = (|| {
            loop {
                if let Some(mut stream) = handoff.accept(child.try_wait()?.is_some())? {
                    let bytes: Vec<(Vec<u8>, Vec<u8>)> = crate::read_frame(&mut stream)?;
                    return Ok(Self(
                        bytes
                            .into_iter()
                            .map(|(k, v)| (OsString::from_vec(k), OsString::from_vec(v)))
                            .collect(),
                        cwd.to_owned(),
                    ));
                }
                let mut buffer = [0u8; 8192];
                match reader.read(&mut buffer) {
                    Ok(0) => bail!(
                        "Shell {} closed its terminal before handoff",
                        handoff.description
                    ),
                    Ok(_) => continue,
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    Err(e) if e.kind() == ErrorKind::WouldBlock => (),
                    Err(e) => return Err(e.into()),
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        })();
        drop(reader);
        drop(pair.master);
        if child.try_wait()?.is_none() {
            let _ = child.kill();
            child.wait()?;
        }
        result
    }
    pub fn get(&self, key: &str) -> Option<&OsStr> {
        self.0
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_os_str())
    }
    pub fn executable(&self, name: &str) -> Result<PathBuf> {
        let path = self
            .get("PATH")
            .context("The workspace shell did not export PATH")?;
        std::env::split_paths(path)
            .map(|p| self.1.join(p).join(name))
            .find(|p| {
                p.is_file()
                    && std::ffi::CString::new(p.as_os_str().as_bytes())
                        .is_ok_and(|c| unsafe { libc::access(c.as_ptr(), libc::X_OK) } == 0)
            })
            .with_context(|| format!("{name} is missing from the workspace shell's PATH"))
    }
    pub fn command(&self, path: &Path) -> Command {
        let mut cmd = Command::new(path);
        cmd.env_clear().envs(self.0.iter().map(|(k, v)| (k, v)));
        cmd
    }
}
