use std::{
    collections::VecDeque,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    time::Instant,
};

use super::{
    Administration, BufferedCommand, CONSOLE, ConsoleInput, Effect, StartupState, private_convar,
};
use crate::{
    config::StartupCommand,
    scripting::{CHILD_PROCESS_PERMISSION, CSHARP_PERMISSION, WORKER_PERMISSION},
};

const FILE_BYTES: u64 = 1024 * 1024;
const TOTAL_BYTES: u64 = 8 * FILE_BYTES;
const FILES: usize = 128;
pub(super) const COMMANDS: usize = 16_384;
const DEPTH: usize = 32;

pub(super) struct Batch {
    file: Option<PathBuf>,
    commands: VecDeque<BufferedCommand>,
}

#[derive(Default)]
pub(super) struct Execution {
    /// Running batches. An `exec` runs its batch before the rest of the one it is in.
    pub(super) batches: Vec<Batch>,
    files: usize,
    bytes: u64,
}

fn resolve(root: &Path, name: &str) -> Option<PathBuf> {
    if name.starts_with('@') {
        return None;
    }
    let relative = crate::scripting::manifest::relative_path(name).ok()?;
    let root = root.canonicalize().ok()?;
    let path = root.join(relative).canonicalize().ok()?;
    (path.starts_with(root) && path.extension()?.eq_ignore_ascii_case("cfg") && path.is_file())
        .then_some(path)
}

impl Execution {
    fn read(&mut self, root: &Path, name: &str) -> Result<(PathBuf, String), String> {
        let depth = self
            .batches
            .iter()
            .filter(|batch| batch.file.is_some())
            .count();
        if depth == 0 {
            (self.files, self.bytes) = (0, 0);
        }
        if depth >= DEPTH {
            return Err(format!("nested exec depth limit exceeded: {name}\n"));
        }
        if self.files >= FILES {
            return Err("too many runtime configuration files\n".into());
        }
        self.files += 1;
        let missing = || format!("No such config file: {name}\n");
        let path = resolve(root, name).ok_or_else(missing)?;
        if self
            .batches
            .iter()
            .any(|batch| batch.file.as_ref() == Some(&path))
        {
            return Err(format!("cyclic exec: {name}\n"));
        }
        let limit = FILE_BYTES.min(TOTAL_BYTES - self.bytes);
        let mut bytes = Vec::new();
        File::open(&path)
            .map_err(|_| missing())?
            .take(limit + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| format!("cannot read config {name}\n"))?;
        if bytes.len() as u64 > limit {
            return Err(format!("runtime config byte limit exceeded: {name}\n"));
        }
        self.bytes += bytes.len() as u64;
        let text =
            String::from_utf8(bytes).map_err(|_| format!("invalid UTF-8 in config {name}\n"))?;
        Ok((path, text))
    }
}

impl Administration {
    /// Adds a file to the command buffer and runs the buffer, like FXServer.
    pub(super) fn execute_config(
        &self,
        name: &str,
        principals: &[String],
        source: u16,
        caller: Option<&str>,
    ) {
        let root = StartupState::read(&self.state).server_root.clone();
        let result = self.exec.borrow_mut().read(&root, name);
        match result {
            Err(message) => self.diagnostic(&message),
            Ok((path, text)) => {
                let commands = ConsoleInput::line(text.trim_start_matches('\u{feff}'))
                    .filter(|input| {
                        !matches!(input.name.as_str(), "set" | "seta" | "sets" | "setr")
                            || input.args.first().is_none_or(|key| !private_convar(key))
                    })
                    .map(StartupCommand::Console);
                self.append(commands, principals, source, caller);
                self.begin_batch(Some(path));
            }
        }
    }

    /// Takes the buffered commands up to the next `wait`. Nothing runs during a `wait`.
    fn begin_batch(&self, file: Option<PathBuf>) -> bool {
        let mut buffer = self.buffer.borrow_mut();
        if self.resume.get().is_some() || buffer.is_empty() {
            return false;
        }
        let end = buffer
            .iter()
            .position(|command| {
                matches!(
                    &command.action,
                    StartupCommand::Console(input) | StartupCommand::Assign(input)
                        if input.name == "wait"
                )
            })
            .map_or(buffer.len(), |wait| wait + 1);
        let commands = buffer.drain(..end).collect();
        let mut exec = self.exec.borrow_mut();
        exec.batches.push(Batch { file, commands });
        true
    }

    pub(in crate::scripting) fn begin_startup(&self, commands: &[StartupCommand]) {
        let commands = commands
            .iter()
            .map(|action| BufferedCommand {
                action: action.clone(),
                principals: vec![CONSOLE.to_owned()],
                source: 0,
                caller: None,
            })
            .collect();
        let batch = Batch {
            file: None,
            commands,
        };
        self.exec.borrow_mut().batches.push(batch);
    }

    /// Starts the next batch unless a `wait` is still running.
    pub(in crate::scripting) fn begin_frame(&self, now: Instant) -> bool {
        if self.resume.get().is_some_and(|resume| resume <= now) {
            self.resume.set(None);
        }
        self.begin_batch(None)
    }

    /// Runs one command of the innermost batch.
    pub(in crate::scripting) fn step(&self) -> bool {
        self.step_above(0)
    }

    pub(super) fn run_down_to(&self, depth: usize) {
        while self.step_above(depth) {}
    }

    fn step_above(&self, depth: usize) -> bool {
        let command = {
            let mut exec = self.exec.borrow_mut();
            loop {
                if exec.batches.len() <= depth {
                    return false;
                }
                let batch = exec.batches.last_mut().expect("a running batch");
                if let Some(command) = batch.commands.pop_front() {
                    break command;
                }
                exec.batches.pop();
            }
        };
        self.run_command(command);
        true
    }

    fn run_command(&self, command: BufferedCommand) {
        let BufferedCommand {
            action,
            principals,
            source,
            caller,
        } = command;
        let input = match action {
            StartupCommand::Exec(commands) => {
                self.append(commands, &principals, source, caller.as_deref());
                self.begin_batch(None);
                return;
            }
            StartupCommand::Set { name, value, mode } => {
                self.update_convar(None, &name, &value, mode);
                return;
            }
            StartupCommand::FilePermission(grant) => {
                self.queue(Effect::FilePermission(grant));
                return;
            }
            // The unsafe permissions are granted before the first command runs.
            StartupCommand::Assign(input)
                if matches!(
                    input.name.as_str(),
                    CSHARP_PERMISSION | WORKER_PERMISSION | CHILD_PROCESS_PERMISSION
                ) =>
            {
                return;
            }
            StartupCommand::Assign(input) if self.handles(&input.name) => input,
            StartupCommand::Console(input) => input,
            action => {
                action.apply(&self.state);
                return;
            }
        };
        self.dispatch(input, principals, source, caller.as_deref());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ServerConfig;
    use std::fs;

    #[test]
    fn runtime_exec_checks_acl_order_reload_and_boundaries() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("server");
        fs::create_dir(&root)?;
        fs::write(temp.path().join("outside.cfg"), "set phase escaped")?;
        fs::write(
            root.join("outer.cfg"),
            "set phase first\nexec child.cfg; set phase last",
        )?;
        fs::write(root.join("child.cfg"), "set phase middle\nset nested yes")?;
        fs::write(root.join("cycle.cfg"), "exec ./cycle.cfg")?;
        let state = StartupState::new(&ServerConfig::default());
        StartupState::write(&state).server_root = root.clone();
        let admin = Administration::new(state, None, None, Default::default(), Default::default());
        let run =
            |line| admin.capture_console(|| admin.terminal(ConsoleInput::single(line).unwrap()));
        let script = || admin.capture_console(|| admin.execute("probe", "exec child.cfg"));
        assert_eq!(script(), "Access denied for command exec.\n");
        run("add_ace resource.probe command.exec allow");
        assert_eq!(script(), "Access denied for command set.\n".repeat(2));
        assert!(StartupState::read(&admin.state).convar(b"phase").is_none());
        assert_eq!(run("exec outer.cfg"), "");
        let value = |key: &[u8]| {
            StartupState::read(&admin.state)
                .convar(key)
                .unwrap()
                .to_vec()
        };
        assert_eq!(value(b"phase"), b"last");
        assert_eq!(value(b"nested"), b"yes");
        fs::write(root.join("child.cfg"), "set phase reloaded")?;
        assert_eq!(run("exec child.cfg"), "");
        fs::write(
            root.join("pause.cfg"),
            "set phase before\nwait 60000\nset phase after",
        )?;
        run("exec pause.cfg");
        assert_eq!(value(b"phase"), b"before");
        assert!(!admin.begin_frame(Instant::now()));
        assert!(admin.begin_frame(Instant::now() + std::time::Duration::from_secs(61)));
        admin.run_down_to(0);
        assert_eq!(value(b"phase"), b"after");
        assert_eq!(run("exec child.cfg"), "");
        assert_eq!(run("exec absent.cfg"), "No such config file: absent.cfg\n");
        assert_eq!(
            run("exec ../outside.cfg"),
            "No such config file: ../outside.cfg\n"
        );
        assert_eq!(run("exec cycle.cfg"), "cyclic exec: ./cycle.cfg\n");
        for i in 0..=DEPTH {
            fs::write(root.join(format!("{i}.cfg")), format!("exec {}.cfg", i + 1))?;
        }
        assert_eq!(
            run("exec 0.cfg"),
            "nested exec depth limit exceeded: 32.cfg\n"
        );
        assert_eq!(value(b"phase"), b"reloaded");
        Ok(())
    }
}
