//! `cargo kido dev`.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime};

use serde_json::Value;

use crate::{Result, project};

/// How long a bot may take to leave Discord.
const GRACE: Duration = Duration::from_secs(5);

/// `variables` are for the bot, in addition to those in `.env`.
pub fn run(arguments: &[&str], variables: &[(&str, &str)]) -> Result {
    let root = project::root()?;
    let variables = variables.iter().map(|&(name, value)| (name.to_owned(), value.to_owned())).collect();
    let mut bot = Bot { root: root.clone(), variables, child: None, count: 0 };
    let mut seen = None;
    loop {
        let now = changed(&root);
        if seen != Some(now) {
            // Editors write several files in a row.
            if seen.is_some() {
                sleep(Duration::from_millis(150));
            }
            seen = Some(changed(&root));
            match build(&root)? {
                Some(program) => bot.restart(&program, arguments)?,
                None if bot.child.is_some() => println!("The bot before this change keeps running."),
                None => println!("Waiting for a change."),
            }
        }
        bot.look()?;
        sleep(Duration::from_millis(300));
    }
}

/// When a file of the bot changed last, and how many there are.
fn changed(root: &Path) -> (Option<SystemTime>, usize) {
    let mut files = project::sources(root);
    files.extend(["Cargo.toml", "build.rs", ".env"].map(|file| root.join(file)));
    let times = files.iter().filter_map(|file| std::fs::metadata(file).ok()?.modified().ok());
    (times.max(), files.len())
}

/// Builds the bot and returns its program. `None` if it does not compile, which Cargo then has explained.
fn build(root: &Path) -> Result<Option<PathBuf>> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = Command::new(cargo);
    command.args(["build", "--message-format=json-render-diagnostics"]).current_dir(root).stderr(Stdio::inherit());
    let output = command.output()?;
    if !output.status.success() {
        return Ok(None);
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let messages = text.lines().rev().filter_map(|line| serde_json::from_str::<Value>(line).ok());
    let program = messages.filter_map(|message| message.get("executable")?.as_str().map(PathBuf::from)).next();
    Ok(Some(program.ok_or("the package has no program. Is this the folder of the bot?")?))
}

struct Bot {
    root: PathBuf,
    variables: Vec<(String, String)>,
    child: Option<Child>,
    count: u32,
}

impl Bot {
    fn restart(&mut self, program: &Path, arguments: &[&str]) -> Result {
        self.stop();
        // Windows does not let Cargo replace a program that runs, so a copy runs.
        let folder = program.parent().unwrap_or(&self.root).join("kido-dev");
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder)?;
        self.count += 1;
        let mut copy =
            folder.join(format!("{}-{}", program.file_stem().unwrap_or_default().to_string_lossy(), self.count));
        if let Some(extension) = program.extension() {
            copy.set_extension(extension);
        }
        std::fs::copy(program, &copy)?;
        let mut command = Command::new(&copy);
        command.args(arguments).current_dir(&self.root);
        if self.variables.is_empty() {
            // The next one goes on with the session of this one, and gets what happened in between.
            command.env("KIDO_DEV_SESSIONS", folder.join("../kido-dev-sessions"));
        }
        for (name, value) in project::variables(&self.root) {
            // What is set outside of the file counts more.
            if std::env::var_os(&name).is_none() {
                command.env(name, value);
            }
        }
        command.envs(self.variables.iter().cloned());
        self.child = Some(command.spawn()?);
        Ok(())
    }

    /// Says when the bot has ended on its own.
    fn look(&mut self) -> Result {
        if let Some(child) = &mut self.child
            && let Some(status) = child.try_wait()?
        {
            println!("The bot ended with {status}. Waiting for a change.");
            self.child = None;
        }
        Ok(())
    }

    fn stop(&mut self) {
        let Some(mut child) = self.child.take() else { return };
        // Only Unix has a signal that asks politely.
        let asked = cfg!(unix)
            && Command::new("kill")
                .args(["-TERM", &child.id().to_string()])
                .status()
                .is_ok_and(|status| status.success());
        let end = Instant::now() + GRACE;
        while asked && Instant::now() < end {
            if matches!(child.try_wait(), Ok(Some(_))) {
                return;
            }
            sleep(Duration::from_millis(50));
        }
        let _ = child.kill();
        let _ = child.wait();
    }
}

impl Drop for Bot {
    fn drop(&mut self) {
        self.stop();
    }
}
