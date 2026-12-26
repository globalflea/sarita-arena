// Copyright (c) 2026 the Sarita project authors

//! The adapter's own stop request: SIGTERM or SIGINT on Unix (what Arena's graceful stop sends), Ctrl-C or
//! Ctrl-Break on Windows (`CTRL_BREAK_EVENT` is Arena's graceful stop there).

/// Resolves at SIGTERM or SIGINT (never, if neither can be watched).
#[cfg(unix)]
pub(crate) async fn stopping() {
    use tokio::signal::unix::{SignalKind, signal};
    let (Ok(mut term), Ok(mut int)) = (
        signal(SignalKind::terminate()),
        signal(SignalKind::interrupt()),
    ) else {
        eprintln!("cannot watch SIGTERM and SIGINT: stopping only when killed");
        return std::future::pending().await;
    };
    let name = tokio::select! {
        _ = term.recv() => "SIGTERM",
        _ = int.recv() => "SIGINT",
    };
    eprintln!("{name}: stopping");
}

/// Resolves at Ctrl-C or Ctrl-Break (what Arena's graceful stop sends on Windows; never, if neither can be watched).
#[cfg(windows)]
pub(crate) async fn stopping() {
    use tokio::signal::windows::{ctrl_break, ctrl_c};
    let (Ok(mut c), Ok(mut brk)) = (ctrl_c(), ctrl_break()) else {
        eprintln!("cannot watch Ctrl-C and Ctrl-Break: stopping only when killed");
        return std::future::pending().await;
    };
    let name = tokio::select! {
        _ = c.recv() => "Ctrl-C",
        _ = brk.recv() => "Ctrl-Break",
    };
    eprintln!("{name}: stopping");
}
