#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{
    net::{SocketAddr, TcpStream},
    path::PathBuf,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

const SERVER_ADDR: &str = "127.0.0.1:3001";

fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(|p| p.to_path_buf())
}

/// With no console in release builds, panics would vanish. Write them to crash.log next to the exe.
fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        if let Some(dir) = exe_dir() {
            let _ = std::fs::write(dir.join("crash.log"), format!("{info}"));
        }
    }));
}

/// Config comes from a `.env` next to the exe (SUPABASE_URL, SUPABASE_ANON_KEY, ...),
/// then from the working directory (handy for `cargo run`).
fn load_env() {
    if let Some(dir) = exe_dir() {
        let _ = dotenvy::from_path(dir.join(".env"));
    }
    let _ = dotenvy::dotenv();
}

fn server_up() -> bool {
    let addr: SocketAddr = SERVER_ADDR.parse().expect("valid addr");
    TcpStream::connect_timeout(&addr, Duration::from_millis(250)).is_ok()
}

/// Release builds start the bundled lb-server.exe (hidden) if nothing is listening on :3001.
/// Debug builds leave the server to you (`cargo run -p lb-server`) so you keep its logs.
fn start_server() -> Option<Child> {
    if cfg!(debug_assertions) || server_up() {
        return None;
    }
    let dir = exe_dir()?;
    let exe = dir.join(if cfg!(windows) { "lb-server.exe" } else { "lb-server" });
    if !exe.exists() {
        return None;
    }

    let mut cmd = Command::new(exe);
    cmd.current_dir(&dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }

    let mut child = cmd.spawn().ok()?;

    // Give it a few seconds to open the port (it connects to Postgres first).
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(8) {
        if server_up() {
            break;
        }
        // Server already died (bad config)? Stop waiting; see lb-server.log.
        if matches!(child.try_wait(), Ok(Some(_))) {
            break;
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    Some(child)
}

fn main() -> iced::Result {
    install_panic_hook();
    load_env();

    let mut server = start_server();
    let result = lb_ui::run();

    if let Some(child) = server.as_mut() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}