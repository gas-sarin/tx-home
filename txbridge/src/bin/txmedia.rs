//! Ponte de mídia nos dois sentidos:
//!  - Android -> MPRIS: publica org.mpris.MediaPlayer2.android no D-Bus da sessão;
//!  - MPRIS -> Android: player do Linux tocando vira notificação com botões.
//! `txmedia` roda o daemon; `txmedia ctl <nome-no-bus> <Método>` é usado pelos botões.
use std::collections::HashMap;
use std::sync::mpsc::{channel, Sender};
use std::time::Duration;
use txphone::backend::{native_home, termux};
use txphone::media::{self, Action, Media};
use zbus::blocking::{connection, fdo::DBusProxy, Connection, Proxy};
use zbus::interface;
use zbus::zvariant::{ObjectPath, OwnedValue, Value};

const NAME: &str = "org.mpris.MediaPlayer2.android";
const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";

struct Root;

#[interface(name = "org.mpris.MediaPlayer2")]
impl Root {
    fn raise(&self) {}
    fn quit(&self) {}
    #[zbus(property)]
    fn can_quit(&self) -> bool { false }
    #[zbus(property)]
    fn can_raise(&self) -> bool { false }
    #[zbus(property)]
    fn has_track_list(&self) -> bool { false }
    #[zbus(property)]
    fn identity(&self) -> String { "Android".into() }
    #[zbus(property)]
    fn supported_uri_schemes(&self) -> Vec<String> { vec![] }
    #[zbus(property)]
    fn supported_mime_types(&self) -> Vec<String> { vec![] }
}

struct Player {
    now: Option<Media>,
    tx: Sender<Action>,
}

impl Player {
    fn send(&self, a: Action) {
        let _ = self.tx.send(a);
    }
}

#[interface(name = "org.mpris.MediaPlayer2.Player")]
impl Player {
    fn play_pause(&self) { self.send(Action::PlayPause) }
    fn play(&self) { self.send(Action::Play) }
    fn pause(&self) { self.send(Action::Pause) }
    fn next(&self) { self.send(Action::Next) }
    fn previous(&self) { self.send(Action::Previous) }
    fn stop(&self) { self.send(Action::Stop) }

    #[zbus(property)]
    fn playback_status(&self) -> String {
        match &self.now {
            Some(m) if m.playing => "Playing",
            Some(_) => "Paused",
            None => "Stopped",
        }
        .into()
    }

    #[zbus(property)]
    fn metadata(&self) -> HashMap<String, OwnedValue> {
        let mut map = HashMap::new();
        let Some(m) = &self.now else { return map };
        let mut put = |k: &str, v: Value| {
            if let Ok(v) = OwnedValue::try_from(v) {
                map.insert(k.to_string(), v);
            }
        };
        put("mpris:trackid", ObjectPath::from_static_str_unchecked("/android/track").into());
        put("xesam:title", m.title.clone().into());
        put("xesam:artist", vec![m.artist.clone()].into());
        put("xesam:album", m.album.clone().into());
        if m.duration_ms > 0 {
            put("mpris:length", (m.duration_ms * 1000).into());
        }
        map
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn position(&self) -> i64 {
        self.now.as_ref().map_or(0, |m| m.position_ms * 1000)
    }
    #[zbus(property)]
    fn can_control(&self) -> bool { true }
    #[zbus(property)]
    fn can_play(&self) -> bool { self.now.is_some() }
    #[zbus(property)]
    fn can_pause(&self) -> bool { self.now.is_some() }
    #[zbus(property)]
    fn can_go_next(&self) -> bool { self.now.is_some() }
    #[zbus(property)]
    fn can_go_previous(&self) -> bool { self.now.is_some() }
    #[zbus(property)]
    fn can_seek(&self) -> bool { false }
}

fn set_bus() {
    if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() {
        let p = native_home().join(".cache/tx-bus");
        std::env::set_var("DBUS_SESSION_BUS_ADDRESS", format!("unix:path={}", p.display()));
    }
}

/// (nome no bus, título, artista, tocando) do primeiro player do Linux ativo.
fn linux_player(conn: &Connection) -> Option<(String, String, String, bool)> {
    let names = DBusProxy::new(conn).ok()?.list_names().ok()?;
    let mut paused = None;
    for n in names.iter().map(|n| n.as_str()) {
        if !n.starts_with("org.mpris.MediaPlayer2.") || n == NAME {
            continue;
        }
        let Ok(p) = Proxy::new(conn, n, PATH, PLAYER) else { continue };
        let status: String = p.get_property("PlaybackStatus").unwrap_or_default();
        if status != "Playing" && status != "Paused" {
            continue;
        }
        let meta: HashMap<String, OwnedValue> = p.get_property("Metadata").unwrap_or_default();
        let text = |k: &str| meta.get(k).and_then(|v| v.try_clone().ok()).and_then(|v| String::try_from(v).ok());
        let artist = meta
            .get("xesam:artist")
            .and_then(|v| v.try_clone().ok())
            .and_then(|v| Vec::<String>::try_from(v).ok())
            .map(|v| v.join(", "))
            .unwrap_or_default();
        let found = (n.to_string(), text("xesam:title").unwrap_or_default(), artist, status == "Playing");
        if found.3 {
            return Some(found);
        }
        paused.get_or_insert(found);
    }
    paused
}

fn notify(p: &Option<(String, String, String, bool)>) {
    let r = match p {
        None => termux("termux-notification-remove", &["tx-mpris"], None, 10),
        Some((bus, title, artist, playing)) => {
            // o nome vai para um shell: só o alfabeto válido do D-Bus
            if !bus.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)) {
                return;
            }
            let cmd = |m: &str| format!("{}/bin/txmedia ctl {bus} {m}", txphone::backend::prefix().display());
            let title = if title.is_empty() { "Tocando no desktop" } else { title };
            let mut args = vec!["--id", "tx-mpris", "--type", "media", "--title", title, "--content", artist, "--alert-once"];
            if *playing {
                args.push("--ongoing");
            }
            let (prev, play, pause, next) = (cmd("Previous"), cmd("PlayPause"), cmd("PlayPause"), cmd("Next"));
            args.extend(["--media-previous", &prev, "--media-play", &play, "--media-pause", &pause, "--media-next", &next]);
            termux("termux-notification", &args, None, 10)
        }
    };
    if let Err(e) = r {
        eprintln!("notificação: {e}");
    }
}

fn daemon() -> zbus::Result<()> {
    let (tx, rx) = channel();
    let conn = connection::Builder::session()?
        .serve_at(PATH, Root)?
        .serve_at(PATH, Player { now: None, tx })?
        .name(NAME)?
        .replace_existing_names(false) // o app relança de tempos em tempos: só um fica
        .allow_name_replacements(false)
        .build()?;
    let iface = conn.object_server().interface::<_, Player>(PATH)?;
    let mut shown = None;
    let mut failing = false;
    loop {
        let now = match media::info() {
            Ok((m, _)) => {
                failing = false;
                m
            }
            Err(e) => {
                if !failing {
                    eprintln!("mídia do Android: {e}");
                }
                failing = true;
                None
            }
        };
        let changed = {
            let mut p = iface.get_mut();
            // a posição muda o tempo todo e não emite sinal
            let key = |m: &Option<Media>| m.clone().map(|mut m| { m.position_ms = 0; m });
            let changed = key(&p.now) != key(&now);
            p.now = now.clone();
            changed
        };
        if changed {
            let p = iface.get();
            let e = iface.signal_emitter();
            zbus::block_on(async {
                p.playback_status_changed(e).await?;
                p.metadata_changed(e).await?;
                p.can_play_changed(e).await?;
                p.can_pause_changed(e).await?;
                p.can_go_next_changed(e).await?;
                p.can_go_previous_changed(e).await
            })?;
        }
        let linux = linux_player(&conn);
        if linux != shown {
            notify(&linux);
            shown = linux;
        }
        // espera curta tocando, longa parada; um comando acorda na hora
        let wait = if failing { 30 } else if now.is_some_and(|m| m.playing) { 3 } else { 10 };
        if let Ok(a) = rx.recv_timeout(Duration::from_secs(wait)) {
            if let Err(e) = media::control(a) {
                eprintln!("{}: {e}", a.name());
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    }
}

fn main() {
    set_bus();
    let a: Vec<String> = std::env::args().skip(1).collect();
    let r = match a.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [] | ["run"] => daemon(),
        ["ctl", bus, method @ ("PlayPause" | "Next" | "Previous")] => Connection::session()
            .and_then(|c| c.call_method(Some(*bus), PATH, Some(PLAYER), *method, &()).map(drop)),
        _ => {
            eprintln!("uso: txmedia [run | ctl <bus> PlayPause|Next|Previous]");
            std::process::exit(2);
        }
    };
    if let Err(e) = r {
        if matches!(e, zbus::Error::NameTaken) {
            return; // já está rodando
        }
        eprintln!("txmedia: {e}");
        std::process::exit(1);
    }
}
