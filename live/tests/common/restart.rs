// Copyright (c) 2026 the Sarita project authors

//! The bench of the live tests that restart a process: a folder with the restart service
//! (`tests/scenarios/live/restart/`), a free port
//! for it, its state file, and live runs of scenario and environment text there.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sarita_arena::run::RunOutcome;
use sarita_arena::trace::Frame;
use sarita_arena_live::{LiveError, LiveRuntime, LiveSettings, ReservedPorts, run_live};

/// A folder with `service.mjs` and `panel.grl`, a port and a state file.
pub struct Bench {
    /// The folder.
    pub dir: PathBuf,
    /// A port that was free when the bench was made.
    pub port: u16,
    /// The service's state file.
    pub state: PathBuf,
}

/// A port no one listens on now.
pub fn free_port() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .unwrap()
}

impl Bench {
    /// A new bench in a folder of its own under `root` (the system's temporary folder by default).
    pub fn new(label: &str, root: Option<&Path>) -> Bench {
        let dir = match root {
            Some(root) => {
                let dir = root.join(format!("{label}-{}", free_port()));
                std::fs::create_dir_all(&dir).unwrap();
                dir
            }
            None => super::temp_dir(label),
        };
        let source = super::workspace().join("tests/scenarios/live/restart");
        for file in ["service.mjs", "panel.grl"] {
            std::fs::copy(source.join(file), dir.join(file)).unwrap();
        }
        let state = dir.join("state.txt");
        Bench {
            dir,
            port: free_port(),
            state,
        }
    }

    /// The environment block of the service as `uut name` on `port`, with `extra` properties and `env` entries.
    pub fn uut(&self, name: &str, port: u16, extra: &str, env: &str) -> String {
        format!(
            r#"uut {name} {{ protocol: "http"; url: "http://127.0.0.1:{port}"; start: "node service.mjs"; cwd: "."; env {{ PORT: "{port}"; PANEL_URL: "${{Panel.url}}"; STATE_FILE: "{}"; {env} }} ready: "GET /health"; readyTimeout: 10s; logs: capture; {extra} }}"#,
            self.state.display()
        )
    }

    /// An environment with `uuts` and the `Panel` mock on a free port.
    pub fn environment(&self, uuts: &str) -> String {
        format!(
            "environment \"restart\" {{\n    {uuts}\n    mock Panel {{ protocol: \"http\"; listen: \"127.0.0.1:0\"; }}\n}}\n"
        )
    }

    /// Runs `scenario` against `environment` for `max_ms`; the outcome (or the error) and how long it took.
    pub fn try_run(
        &self,
        scenario: &str,
        environment: &str,
        max_ms: u64,
    ) -> (Result<RunOutcome, LiveError>, Duration) {
        let plan = super::plan(&self.dir, scenario);
        let env = super::environment(&self.dir, environment);
        let reserved = ReservedPorts::reserve(&env).unwrap();
        let runtime = LiveRuntime::new().unwrap();
        let settings = LiveSettings {
            seed: 42,
            max_duration: super::millis(max_ms),
        };
        let began = Instant::now();
        let outcome = run_live(&runtime, &plan, &env, settings, None, &reserved, &mut |l| {
            eprintln!("{l}")
        });
        drop(runtime);
        (outcome, began.elapsed())
    }

    /// [`try_run`](Self::try_run) that must succeed.
    pub fn run(&self, scenario: &str, environment: &str, max_ms: u64) -> RunOutcome {
        self.try_run(scenario, environment, max_ms).0.unwrap()
    }

    /// The state file's lines.
    pub fn lines(&self) -> Vec<String> {
        std::fs::read_to_string(&self.state)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// The pids of the state file's lines starting with `word`.
    pub fn pids(&self, word: &str) -> Vec<i32> {
        self.lines()
            .iter()
            .filter_map(|l| l.strip_prefix(word)?.trim().parse().ok())
            .collect()
    }

    /// Whether every pid the service wrote (its starts and children) is gone, waiting up to 3 s.
    pub fn nothing_left(&self) -> bool {
        let deadline = Instant::now() + Duration::from_secs(3);
        let pids: Vec<i32> = self
            .pids("start ")
            .into_iter()
            .chain(self.pids("child "))
            .collect();
        while Instant::now() < deadline {
            if pids.iter().all(|p| !super::running(*p)) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }
}

/// The frames of one type.
pub fn frames<'o>(outcome: &'o RunOutcome, event_type: &str) -> Vec<&'o Frame> {
    outcome
        .frames
        .iter()
        .filter(|f| f.event_type == event_type)
        .collect()
}

/// The payloads of one type's frames.
pub fn payloads(outcome: &RunOutcome, event_type: &str) -> Vec<String> {
    frames(outcome, event_type)
        .iter()
        .map(|f| f.payload.clone())
        .collect()
}

/// The position of the first frame of `event_type` whose payload contains `text`.
pub fn position(outcome: &RunOutcome, event_type: &str, text: &str) -> Option<usize> {
    outcome
        .frames
        .iter()
        .position(|f| f.event_type == event_type && f.payload.contains(text))
}

/// How many file descriptors this process has open.
pub fn open_files() -> usize {
    let folder = if Path::new("/dev/fd").is_dir() {
        "/dev/fd"
    } else {
        "/proc/self/fd"
    };
    std::fs::read_dir(folder).map(|d| d.count()).unwrap_or(0)
}
