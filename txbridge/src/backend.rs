//! Root primeiro, API do Android (Termux:API embutida) como plano B.
//! TX_BRIDGE=auto|root|api força um caminho; ~/.config/tx/noroot desliga o root.
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub type Result<T> = std::result::Result<T, String>;

/// Qual caminho respondeu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Via {
    Root,
    Api,
}

pub fn prefix() -> PathBuf {
    std::env::var_os("TX_PREFIX")
        .map(PathBuf::from)
        .unwrap_or_else(|| "/data/data/com.termux/files/usr".into())
}

/// HOME do Termux (não o do Arch): é vizinho do $PREFIX.
pub fn native_home() -> PathBuf {
    prefix().parent().map(|p| p.join("home")).unwrap_or_default()
}

pub(crate) fn run(mut cmd: Command, stdin: Option<&str>, limit: Duration) -> Result<String> {
    let name = cmd.get_program().to_string_lossy().into_owned();
    cmd.stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("{name}: {e}"))?;
    let writer = child.stdin.take().zip(stdin.map(str::to_owned)).map(|(mut pipe, data)| {
        thread::spawn(move || {
            let _ = pipe.write_all(data.as_bytes());
        })
    });
    let drain = |r: Option<Box<dyn Read + Send>>| {
        thread::spawn(move || {
            let mut v = Vec::new();
            if let Some(r) = r {
                let _ = r.take(4 << 20).read_to_end(&mut v);
            }
            String::from_utf8_lossy(&v).into_owned()
        })
    };
    let out = drain(child.stdout.take().map(|s| Box::new(s) as _));
    let err = drain(child.stderr.take().map(|s| Box::new(s) as _));
    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().map_err(|e| e.to_string())? {
            break s;
        }
        if start.elapsed() >= limit {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("{name}: tempo esgotado"));
        }
        thread::sleep(Duration::from_millis(15));
    };
    if let Some(w) = writer {
        let _ = w.join();
    }
    let (out, err) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
    if status.success() {
        Ok(out)
    } else {
        Err(format!("{name}: {status}: {}", err.trim()))
    }
}

fn su_path() -> String {
    std::env::var("TX_SU").unwrap_or_else(|_| {
        if std::path::Path::new("/system/bin/su").exists() {
            "/system/bin/su".into()
        } else {
            "su".into()
        }
    })
}

/// Roda `script` como root. O chamador só pode interpolar dados já validados.
pub fn su(script: &str) -> Result<String> {
    if native_home().join(".config/tx/noroot").exists() {
        return Err("root desligado (~/.config/tx/noroot)".into());
    }
    let mut c = Command::new(su_path());
    c.args(["-c", script]).env_remove("LD_PRELOAD").env_remove("LD_LIBRARY_PATH");
    run(c, None, Duration::from_secs(8))
}

pub fn has_root() -> bool {
    su("id -u").map(|o| o.trim() == "0").unwrap_or(false)
}

fn api_command(path: PathBuf) -> Command {
    let p = prefix();
    let mut c = Command::new(path);
    c.env("PREFIX", &p)
        .env("TMPDIR", p.join("tmp"))
        .env("PATH", format!("{}:/system/bin", p.join("bin").display()))
        .env_remove("LD_LIBRARY_PATH")
        .env_remove("LD_PRELOAD");
    c
}

/// Um comando termux-* de $PREFIX/bin.
pub fn termux(name: &str, args: &[&str], stdin: Option<&str>, secs: u64) -> Result<String> {
    let mut c = api_command(prefix().join("bin").join(name));
    c.args(args);
    run(c, stdin, Duration::from_secs(secs))
}

/// Método "TxPhone" do app (atender, desligar, mídia, permissões).
pub fn app(action: &str) -> Result<String> {
    let mut c = api_command(prefix().join("libexec/termux-api"));
    c.args(["TxMedia", "--es", "action", action]);
    let out = run(c, None, Duration::from_secs(15))?;
    match out.trim().strip_prefix("error:") {
        Some(e) => Err(e.trim().to_string()),
        None if out.trim().is_empty() => Err("o app não respondeu (APK antigo?)".into()),
        None => Ok(out),
    }
}

pub fn root_then_api<T>(
    root: impl FnOnce() -> Result<T>,
    api: impl FnOnce() -> Result<T>,
) -> Result<(T, Via)> {
    let mode = std::env::var("TX_BRIDGE").unwrap_or_default();
    let mut why = String::new();
    if mode != "api" {
        match root() {
            Ok(v) => return Ok((v, Via::Root)),
            Err(e) if mode == "root" => return Err(e),
            Err(e) => why = e,
        }
    }
    api().map(|v| (v, Via::Api)).map_err(|e| {
        if why.is_empty() {
            e
        } else {
            format!("root: {why}; api: {e}")
        }
    })
}
