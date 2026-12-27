//! `sh` and `git`.

use std::borrow::Cow;
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use kido::Result;
use kido::handler::State;
use regex_lite::Regex;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::process::{Child, Command};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::{Instant, sleep};

use crate::audit::Outcome;
use crate::lock;
use crate::mode::{Live, Mode, ModeContext, Output};
use crate::redact::{Cut, Redactor};
use crate::stream::Stream;
use crate::text::{PAGE, duration, last_page};

const CHUNK: usize = 16 * 1024;
/// Commands that are done by then show their output once, without a live message before it.
const QUICK: Duration = Duration::from_millis(500);
/// Time for a command to end on its own before it is forced to.
const GRACE: Duration = Duration::from_millis(1500);
/// Time for the last output after a command has ended. Something it left in the background can keep the
/// output open for as long as it likes.
const LAST_OUTPUT: Duration = Duration::from_secs(2);

pub(crate) struct Settings {
    pub program: String,
    pub timeout: Duration,
}

impl Default for Settings {
    fn default() -> Self {
        let program = if cfg!(windows) {
            "powershell.exe".to_owned()
        } else {
            std::env::var("SHELL").ok().filter(|shell| !shell.is_empty()).unwrap_or("/bin/sh".to_owned())
        };
        Self { program, timeout: Duration::from_secs(5 * 60) }
    }
}

pub(crate) fn modes<S: State>(settings: Settings, folder: Arc<Path>) -> Vec<Mode<S>> {
    let settings = Arc::new(settings);
    let runner = |before: &'static str| {
        let (settings, folder) = (settings.clone(), folder.clone());
        move |ctx: ModeContext<S>| {
            let (settings, folder) = (settings.clone(), folder.clone());
            async move {
                let command = format!("{before}{}", ctx.input());
                if command.trim().is_empty() {
                    return Ok(Output::code("Usage: sh <command>").failed());
                }
                run(&ctx, &settings, &folder, &command).await
            }
        }
    };
    vec![
        Mode::new("sh", "Run a command on the machine of the bot", runner(""))
            .alias("exec")
            .alias("bash")
            .alias("shell")
            .alias("$")
            .usage("sh <command>")
            .example("$ cargo --version"),
        Mode::new("git", "Run git", runner("git ")).usage("git <arguments>").example("git log --oneline -5"),
    ]
}

async fn run<S: State>(ctx: &ModeContext<S>, settings: &Settings, folder: &Path, text: &str) -> Result<Output> {
    let mut child = command(&settings.program, text).current_dir(folder).spawn()?;
    let mut tree = Tree::of(&child)?;
    let (mut stdin, mut stdout, mut stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
    let (mut out, mut err) = (vec![0; CHUNK], vec![0; CHUNK]);
    let printed = Arc::new(Mutex::new(Stream::default()));

    let mut live: Option<(Live, UnboundedReceiver<String>)> = None;
    let mut typed: Vec<u8> = Vec::new();
    let mut end = None;
    let mut exit = None;
    let show = sleep(QUICK);
    let limit = sleep(settings.timeout);
    tokio::pin!(show, limit);

    while exit.is_none() || stdout.is_some() || stderr.is_some() {
        tokio::select! {
            count = read(&mut stdout, &mut out), if stdout.is_some() => {
                keep(&printed, &out, count, &mut stdout);
            }
            count = read(&mut stderr, &mut err), if stderr.is_some() => {
                keep(&printed, &err, count, &mut stderr);
            }
            status = child.wait(), if exit.is_none() => {
                exit = Some(status?);
                tree.release();
                limit.as_mut().reset(Instant::now() + LAST_OUTPUT);
            }
            () = &mut show, if live.is_none() && exit.is_none() => {
                let (printed, redactor) = (printed.clone(), ctx.console.redactor.clone());
                let head = format!("$ {text}\n");
                live = Some(ctx.live_command(move || format!("{head}{}", tail(&printed, &redactor))).await);
            }
            line = next(&mut live) => typed.extend(line.into_bytes()),
            sent = write(&mut stdin, &typed), if !typed.is_empty() => match sent {
                Some(count) => drop(typed.drain(..count)),
                // It does not read any more.
                None => (typed, stdin) = (Vec::new(), None),
            },
            () = ctx.stopped(), if end.is_none() && exit.is_none() => {
                end = Some(Outcome::Stopped);
                tree.end(false);
                limit.as_mut().reset(Instant::now() + GRACE);
            }
            () = &mut limit => {
                if exit.is_some() {
                    break;
                }
                if end.is_none() {
                    end = Some(Outcome::TimedOut);
                    tree.end(false);
                } else {
                    tree.end(true);
                }
                limit.as_mut().reset(Instant::now() + GRACE);
            }
        }
        if let Some((live, _)) = &live {
            live.update();
        }
    }

    let output = clean(lock(&printed).text(), &ctx.console.redactor);
    let mut output = Output::code(output.trim_end()).language("ansi");
    if let Some(end) = end {
        output.outcome = end;
        return Ok(match end {
            Outcome::TimedOut => output.status(format!("stopped after {}", duration(settings.timeout))),
            _ => output.status("stopped"),
        });
    }
    Ok(match exit {
        Some(status) if status.success() => output,
        Some(status) => {
            output.status(status.code().map_or("killed".to_owned(), |code| format!("exit {code}"))).failed()
        }
        None => output,
    })
}

/// A process and everything it started. They end when this is dropped, unless it was released before.
#[cfg(unix)]
struct Tree(Option<rustix::process::Pid>);

#[cfg(unix)]
impl Tree {
    /// The process has to lead a process group.
    fn of(child: &Child) -> Result<Self> {
        Ok(Self(child.id().and_then(|id| rustix::process::Pid::from_raw(i32::try_from(id).ok()?))))
    }

    fn end(&mut self, now: bool) {
        use rustix::process::{Signal, kill_process_group};
        if let Some(group) = self.0 {
            // It fails if all of them have ended by themselves.
            let _ = kill_process_group(group, if now { Signal::KILL } else { Signal::TERM });
        }
    }

    fn release(&mut self) {
        self.0 = None;
    }
}

#[cfg(unix)]
impl Drop for Tree {
    fn drop(&mut self) {
        self.end(true);
    }
}

/// A process and everything it started. Windows ends them when the job is dropped.
#[cfg(windows)]
struct Tree(Option<win32job::Job>);

#[cfg(windows)]
impl Tree {
    fn of(child: &Child) -> Result<Self> {
        let job = win32job::Job::create_with_limit_info(win32job::ExtendedLimitInfo::new().limit_kill_on_job_close())?;
        if let Some(process) = child.raw_handle() {
            job.assign_process(process as isize)?;
        }
        Ok(Self(Some(job)))
    }

    /// Windows has no way to ask a program without a window to end.
    fn end(&mut self, _now: bool) {
        self.0 = None;
    }

    /// Lets the processes that are left go on.
    fn release(&mut self) {
        if let Some(job) = &self.0
            && let Err(error) = job.set_extended_limit_info(&win32job::ExtendedLimitInfo::new())
        {
            tracing::warn!(%error, "programs that a command left behind end with it");
        }
        self.0 = None;
    }
}

fn command(program: &str, text: &str) -> Command {
    let mut command = Command::new(program);
    let name = Path::new(program).file_stem().and_then(|name| name.to_str()).unwrap_or_default().to_lowercase();
    match name.as_str() {
        "powershell" | "pwsh" => {
            command.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command"]);
            // Without this, it writes in the code page of the console.
            command.arg(format!("[Console]::OutputEncoding = [Text.Encoding]::UTF8; {text}"));
        }
        // It has its own rules for quotes, which the usual escapes would break.
        #[cfg(windows)]
        "cmd" => {
            command.raw_arg(format!("/d /s /c \"{text}\""));
        }
        _ => {
            command.args(["-c", text]);
        }
    }
    #[cfg(unix)]
    command.process_group(0);
    // Most programs only use colors when a person is watching.
    command.env("FORCE_COLOR", "1").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    command.kill_on_drop(true);
    command
}

async fn read(from: &mut Option<impl AsyncRead + Unpin>, buffer: &mut [u8]) -> usize {
    match from {
        // An error ends the output just as well.
        Some(from) => from.read(buffer).await.unwrap_or_default(),
        None => 0,
    }
}

async fn write(to: &mut Option<impl AsyncWrite + Unpin>, bytes: &[u8]) -> Option<usize> {
    to.as_mut()?.write(bytes).await.ok().filter(|&count| count > 0)
}

/// What the owner sends next. Without a live message, there is no way to send something.
async fn next(live: &mut Option<(Live, UnboundedReceiver<String>)>) -> String {
    let line = match live {
        Some((_, typed)) => typed.recv().await,
        None => None,
    };
    match line {
        Some(line) => line,
        None => std::future::pending().await,
    }
}

fn keep<R>(printed: &Mutex<Stream>, buffer: &[u8], count: usize, from: &mut Option<R>) {
    match buffer.get(..count) {
        Some(chunk) if count > 0 => lock(printed).push(chunk),
        _ => *from = None,
    }
}

fn tail(printed: &Mutex<Stream>, redactor: &Redactor) -> String {
    last_page(&clean(lock(printed).tail(4 * PAGE), redactor))
}

/// Keeps the colors and takes out secrets and everything else that controls a terminal.
fn clean((text, cut): (&str, Cut), redactor: &Redactor) -> String {
    static CONTROLS: LazyLock<Regex> = LazyLock::new(|| {
        let codes = r"\x1b\[[0-9;?]*[ -/]*[@-ln-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b[()][0-9A-Za-z]|\x1b[=>78]|\x1b\[?[0-9;?]*$";
        Regex::new(codes).expect("the expression is valid")
    });
    static COLORS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x1b\[[0-9;]*m").expect("the expression is valid"));
    let text = CONTROLS.replace_all(text, "").replace("\r\n", "\n");
    // A progress bar goes back to the start of its line and writes over it.
    let line = |line: &str| line.trim_end_matches('\r').rsplit('\r').next().unwrap_or_default().to_owned();
    let text = text.split('\n').map(line).collect::<Vec<_>>().join("\n");
    let plain = COLORS.replace_all(&text, "");
    // Colors can be in the middle of a secret, for example when `grep` marks what it found.
    match redactor.redact_cut(&plain, cut) {
        Cow::Owned(hidden) => hidden,
        Cow::Borrowed(_) => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_colors_are_kept() {
        let clean = |text| clean((text, Cut::default()), &Redactor::default());
        assert_eq!(clean("\x1b[2K\x1b[1;32mok\x1b[0m\x1b]0;title\x07 \x1b(Bdone\r\n"), "\x1b[1;32mok\x1b[0m done\n");
        assert_eq!(clean("10 %\r50 %\r100 %\r\nnext\r"), "100 %\nnext");
        assert_eq!(clean("half a code \x1b[3"), "half a code ");
    }

    #[test]
    fn a_secret_with_colors_inside_is_hidden() {
        let hide = Redactor::new(["supersecretvalue".to_owned()]);
        let clean = |text, start, end| clean((text, Cut { start, end }), &hide);
        assert_eq!(clean("a super\x1b[31msecret\x1b[0mvalue b", false, false), "a [redacted] b");
        assert_eq!(clean("a super\x1b[Ksecretvalue b", false, false), "a [redacted] b");
        assert_eq!(clean("sec\x1b[31mret\x1b[0mvalue b", true, false), "[redacted] b");
        assert_eq!(clean("a super\x1b[31msec\x1b[", false, true), "a [redacted]");
    }
}
