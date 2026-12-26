// Copyright (c) 2026 the Sarita project authors

//! The net adapter as a long-lived remote service for the tests: on a loopback port with TLS (a test certificate
//! authority) and a token from the environment; and a TCP relay between Arena and it whose connections a test can
//! cut (a link that drops mid-run).

use std::io::{BufRead, BufReader};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The token the tests' remote adapter wants.
pub const TOKEN: &str = "net-secret-7";

/// A running remote net adapter; killed when dropped.
pub struct Remote {
    child: Child,
    pub port: u16,
    pub dir: PathBuf,
    pub log: Arc<Mutex<String>>,
}

impl Remote {
    /// Starts `sarita-arena-net-adapter --listen tls://127.0.0.1:0` with fresh test certificates in `dir`.
    pub fn start(dir: &Path) -> Remote {
        let made = sarita_arena_test_adapters::tls::make().unwrap();
        std::fs::write(dir.join("cert.pem"), made.cert_pem).unwrap();
        std::fs::write(dir.join("key.pem"), made.key_pem).unwrap();
        std::fs::write(dir.join("ca.pem"), made.ca_pem).unwrap();
        let mut child = Command::new(super::adapter())
            .args(["--listen", "tls://127.0.0.1:0", "--token-env", "NET_TOKEN"])
            .arg("--cert")
            .arg(dir.join("cert.pem"))
            .arg("--key")
            .arg(dir.join("key.pem"))
            .env("NET_TOKEN", TOKEN)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let log = Arc::new(Mutex::new(String::new()));
        let stderr = child.stderr.take().unwrap();
        let shared = Arc::clone(&log);
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                let mut log = shared.lock().unwrap();
                log.push_str(&line);
                log.push('\n');
            }
        });
        let deadline = Instant::now() + Duration::from_secs(10);
        let port = loop {
            let text = log.lock().unwrap().clone();
            if let Some(rest) = text.split("listening on 127.0.0.1:").nth(1) {
                break rest
                    .split(' ')
                    .next()
                    .unwrap()
                    .trim()
                    .parse::<u16>()
                    .unwrap();
            }
            assert!(
                Instant::now() < deadline,
                "the remote net adapter did not start: {text}"
            );
            std::thread::sleep(Duration::from_millis(20));
        };
        Remote {
            child,
            port,
            dir: dir.to_path_buf(),
            log,
        }
    }

    /// Whether the process is still running.
    pub fn running(&mut self) -> bool {
        self.child.try_wait().unwrap().is_none()
    }

    /// What it printed so far.
    pub fn printed(&self) -> String {
        self.log.lock().unwrap().clone()
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A relay on a loopback port to `target`, whose connections [`Relay::cut`] closes.
pub struct Relay {
    pub port: u16,
    open: Arc<Mutex<Vec<TcpStream>>>,
}

impl Relay {
    /// Relays connections to 127.0.0.1:`target`.
    pub fn start(target: u16) -> Relay {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let open = Arc::new(Mutex::new(Vec::new()));
        let shared = Arc::clone(&open);
        std::thread::spawn(move || {
            for client in listener.incoming().map_while(Result::ok) {
                let Ok(server) = TcpStream::connect(("127.0.0.1", target)) else {
                    continue;
                };
                let mut list = shared.lock().unwrap();
                for (mut from, mut to) in [
                    (client.try_clone().unwrap(), server.try_clone().unwrap()),
                    (server.try_clone().unwrap(), client.try_clone().unwrap()),
                ] {
                    std::thread::spawn(move || {
                        let _ = std::io::copy(&mut from, &mut to);
                        let _ = to.shutdown(Shutdown::Write);
                    });
                }
                list.push(client);
                list.push(server);
            }
        });
        Relay { port, open }
    }

    /// Drops every connection (both ends see the link go).
    pub fn cut(&self) {
        for stream in self.open.lock().unwrap().drain(..) {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

/// The shop's environment against a remote net adapter at `port` (its certificate authority in `dir`). With
/// `suite`, Payments' address is written out (a suite starts Shop before the adapter's session).
pub fn shop_env(dir: &Path, port: u16, suite: bool) -> PathBuf {
    let service = super::guide().join("service");
    let payments = if suite {
        "http://127.0.0.1:3941"
    } else {
        "${Payments.url}"
    };
    let text = format!(
        r#"// The shop through a remote net adapter (test).
environment "local, through a remote net adapter" {{
    adapter Net {{ connect: "tls://127.0.0.1:{port}"; token: "${{NET_TOKEN}}"; ca: "{ca}"; }}
    uut Shop {{
        protocol: "Net"; start: "node shop.mjs"; cwd: "{service}";
        env {{ PORT: "3931"; PAYMENTS_URL: "{payments}"; ARENA_TEST: "1"; }}
        reset: true; logs: capture;
        config {{ url: "http://127.0.0.1:3931"; ready: "GET /health"; reset: "POST /test/reset"; }}
    }}
    mock Payments {{ protocol: "Net"; config {{ listen: "127.0.0.1:3941"; }} }}
    tolerance: 200ms;
}}
"#,
        ca = dir.join("ca.pem").display(),
        service = service.display(),
    );
    let path = dir.join(if suite {
        "suite-env.arena"
    } else {
        "env.arena"
    });
    std::fs::write(&path, text).unwrap();
    path
}
