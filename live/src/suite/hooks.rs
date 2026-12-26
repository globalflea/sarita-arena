// Copyright (c) 2026 the Sarita project authors

//! A suite's hooks (Swift `SuiteHookRunner`). A hook that fails stops the rest of its phase and gives the reason.
//! `shell` runs `/bin/sh -c command` (Windows: `cmd /C`, `process::spawn`) in the suite's folder with its output in a temporary file, not a pipe (a
//! command that leaves a background process running must not keep Arena waiting, and that process must never
//! block on a full pipe), as the leader of a new process group: a hook still running at `hookTimeout` is stopped
//! with its whole group (Swift signalled only the shell). `http` sends one request to a UUT of the environment.

use std::fs::File;
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use sarita_arena::VirtualTime;
use sarita_arena::expr::evaluate;
use sarita_arena::lang::ast::{Hook, HookPhase};
use sarita_arena::value::Object;

use crate::interrupts::InterruptHandle;
use crate::process::group::{KillTarget, exit_signal};
use crate::process::spawn;
use crate::runtime::LiveRuntime;
use crate::uuts::LiveUuts;
#[cfg(feature = "http")]
use crate::{body, http_out};

/// Runs the hooks of one suite.
pub(crate) struct HookRunner<'a> {
    pub(crate) directory: PathBuf,
    pub(crate) timeout: Duration,
    pub(crate) runtime: &'a LiveRuntime,
    pub(crate) interrupts: Option<InterruptHandle>,
    /// Process groups of hooks, kept registered for the interrupt watcher until the suite ends (a `beforeAll`
    /// may leave a service running; Arena interrupted stops it too).
    pub(crate) groups: Vec<KillTarget>,
}

impl HookRunner<'_> {
    /// `None` when every hook passed, otherwise why the first failing one failed.
    pub(crate) fn run(
        &mut self,
        phase: HookPhase,
        hooks: &[Hook],
        scenario: Option<&Path>,
        uuts: Option<&LiveUuts>,
        say: &mut dyn FnMut(&str),
    ) -> Option<String> {
        for hook in hooks {
            let reason = match hook {
                Hook::Shell { command, .. } => {
                    say(&format!("   ▸ {}: shell {command}", phase.as_str()));
                    self.shell(command, scenario, say)
                }
                Hook::Http {
                    node,
                    method,
                    path,
                    payload,
                    status,
                    ..
                } => {
                    say(&format!(
                        "   ▸ {}: http {node}: {method} {path}",
                        phase.as_str()
                    ));
                    let body = payload.as_ref().map(|p| evaluate(p, &Object::new()));
                    self.http(uuts, node, method, path, body, *status)
                }
            };
            if let Some(reason) = reason {
                return Some(format!(
                    "{}: {} hook failed: {reason}",
                    hook.location(),
                    phase.as_str()
                ));
            }
        }
        None
    }

    fn shell(
        &mut self,
        command: &str,
        scenario: Option<&Path>,
        say: &mut dyn FnMut(&str),
    ) -> Option<String> {
        let random = std::collections::hash_map::RandomState::new()
            .build_hasher()
            .finish();
        let log = std::env::temp_dir().join(format!(
            "arena-hook-{}-{random:016x}.log",
            std::process::id()
        ));
        let result = self.shell_with_log(command, scenario, &log, say);
        if log.exists()
            && let Err(error) = std::fs::remove_file(&log)
        {
            say(&format!(
                "   ⚠️ could not remove {}: {error}",
                log.display()
            ));
        }
        result
    }

    fn shell_with_log(
        &mut self,
        command: &str,
        scenario: Option<&Path>,
        log: &Path,
        say: &mut dyn FnMut(&str),
    ) -> Option<String> {
        let Ok(output) = File::create(log) else {
            return Some(format!("cannot create {}", log.display()));
        };
        let mut shell = spawn::shell(command, false);
        shell
            .current_dir(&self.directory)
            .env("ARENA_SUITE_DIR", &self.directory)
            .stdin(Stdio::null());
        if let Some(scenario) = scenario {
            shell.env("ARENA_SCENARIO", scenario);
        }
        match output.try_clone() {
            Ok(copy) => shell.stdout(copy).stderr(output),
            Err(error) => return Some(format!("could not run: {error}")),
        };
        let mut child = match shell.spawn() {
            Ok(child) => child,
            Err(error) => return Some(format!("could not run: {error}")),
        };
        drop(shell);
        let target = KillTarget::of(i32::try_from(child.id()).unwrap_or(0));
        if let Some(interrupts) = &self.interrupts {
            interrupts.register(&target);
            self.groups.push(target.to_owned());
        }
        let deadline = Instant::now() + self.timeout;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(20))
                }
                Ok(None) | Err(_) => break None,
            }
        };
        let Some(status) = status else {
            target.ask_to_stop();
            let grace = Instant::now() + Duration::from_secs(2);
            while target.is_alive() && Instant::now() < grace {
                let _ = child.try_wait();
                std::thread::sleep(Duration::from_millis(20));
            }
            target.kill();
            let _ = child.wait();
            let micros = u64::try_from(self.timeout.as_micros()).unwrap_or(u64::MAX);
            let shown = VirtualTime::from_ticks(micros.saturating_mul(1_000)).clock_string();
            return Some(format!("still running after {shown} (stopped)"));
        };
        let lines = output_lines(log, say);
        for line in lines.iter().rev().take(200).rev() {
            say(&format!("     │ {line}"));
        }
        let code = status.code().or_else(|| exit_signal(&status));
        match code {
            Some(0) => None,
            other => {
                let mut why = format!("exit status {}", other.unwrap_or(-1));
                if !lines.is_empty() {
                    let last: Vec<&str> = lines
                        .iter()
                        .rev()
                        .take(10)
                        .rev()
                        .map(String::as_str)
                        .collect();
                    why.push_str("; last output:\n  ");
                    why.push_str(&last.join("\n  "));
                }
                Some(why)
            }
        }
    }

    /// One request to a UUT of the environment; `status` or, without it, any 2xx passes.
    fn http(
        &self,
        uuts: Option<&LiveUuts>,
        node: &str,
        method: &str,
        path: &str,
        payload: Option<sarita_arena::value::Value>,
        status: Option<u16>,
    ) -> Option<String> {
        let Some(uuts) = uuts else {
            return Some("http hooks need an environment".into());
        };
        let Some(base) = uuts.url(node) else {
            return Some(format!("'{node}' is not a uut of the environment"));
        };
        if let Some(adapter) = uuts.via(node) {
            return Some(format!(
                "'{node}' is reached through adapter {adapter}: Arena sends it no HTTP requests of its own, so an http hook cannot reach it (use a shell hook)"
            ));
        }
        let url = format!("{base}{path}");
        let answered = self.request(method, &url, payload, uuts.tls(node));
        let code = match answered {
            Ok(code) => code,
            Err(error) => return Some(format!("{method} {url}: {error}")),
        };
        match status {
            Some(wanted) if wanted == code => None,
            Some(wanted) => Some(format!("{method} {url} answered {code}, expected {wanted}")),
            None if (200..300).contains(&code) => None,
            None => Some(format!("{method} {url} answered {code}")),
        }
    }

    /// Sends one hook request and reads the answer; returns its status.
    #[cfg(feature = "http")]
    fn request(
        &self,
        method: &str,
        url: &str,
        payload: Option<sarita_arena::value::Value>,
        tls: Option<&crate::env::ClientTls>,
    ) -> Result<u16, String> {
        let timeout = self.timeout;
        self.runtime.block_on(async {
            let client = http_out::client_with(timeout, true, tls)?;
            let method =
                reqwest::Method::from_bytes(method.as_bytes()).map_err(|e| e.to_string())?;
            let mut request = client.request(method, url);
            if let Some(payload) = &payload {
                let (text, content_type) = body::encode(payload);
                if let Some(content_type) = content_type {
                    request = request.header("content-type", content_type);
                }
                request = request.body(text);
            }
            let send = async {
                let response = request.send().await.map_err(|e| http_out::describe(&e))?;
                let code = response.status().as_u16();
                http_out::read_body(response).await?;
                Ok::<u16, String>(code)
            };
            tokio::time::timeout(timeout, send)
                .await
                .unwrap_or_else(|_| Err("timed out".into()))
        })
    }

    /// Without HTTP a hook request cannot be sent (a suite with `http` hooks is refused before it starts).
    #[cfg(not(feature = "http"))]
    fn request(
        &self,
        _method: &str,
        _url: &str,
        _payload: Option<sarita_arena::value::Value>,
        _tls: Option<&crate::env::ClientTls>,
    ) -> Result<u16, String> {
        let _ = self.runtime;
        Err(crate::LiveError::not_in_build("HTTP", "http"))
    }
}

fn output_lines(log: &Path, say: &mut dyn FnMut(&str)) -> Vec<String> {
    match std::fs::read(log) {
        Ok(bytes) => String::from_utf8_lossy(&bytes)
            .split('\n')
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect(),
        Err(error) => {
            say(&format!("   ⚠️ could not read the hook output: {error}"));
            Vec::new()
        }
    }
}
