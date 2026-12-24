//! Mídia tocando no Android.
use crate::backend::*;
use serde::Serialize;

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Media {
    pub package: String,
    pub playing: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub position_ms: i64,
    /// 0 quando desconhecida (o dumpsys não informa)
    pub duration_ms: i64,
}

#[derive(Clone, Copy, Debug)]
pub enum Action {
    PlayPause,
    Play,
    Pause,
    Next,
    Previous,
    Stop,
}

impl Action {
    pub fn name(self) -> &'static str {
        match self {
            Action::PlayPause => "play-pause",
            Action::Play => "play",
            Action::Pause => "pause",
            Action::Next => "next",
            Action::Previous => "previous",
            Action::Stop => "stop",
        }
    }
    pub fn parse(s: &str) -> Option<Action> {
        use Action::*;
        [PlayPause, Play, Pause, Next, Previous, Stop].into_iter().find(|a| a.name() == s)
    }
}

/// Melhor sessão do `dumpsys media_session`: a que está tocando; senão a primeira
/// com título. Sessões do próprio com.termux são ignoradas (evita eco).
pub(crate) fn parse_dumpsys(s: &str) -> Result<Option<Media>> {
    if !s.contains("Sessions Stack") {
        return Err("dumpsys media_session em formato desconhecido".into());
    }
    let mut all: Vec<Media> = Vec::new();
    for line in s.lines() {
        let t = line.trim();
        if let Some(p) = t.strip_prefix("package=") {
            all.push(Media { package: p.to_string(), ..Default::default() });
            continue;
        }
        let Some(m) = all.last_mut() else { continue };
        if let Some(st) = t.strip_prefix("state=PlaybackState {state=") {
            let code = st.split(',').next().unwrap_or("");
            // Android antigo: "3"; novo: "PLAYING(3)"
            m.playing = code == "3" || code.ends_with("(3)");
            m.position_ms = st
                .split("position=")
                .nth(1)
                .and_then(|x| x.split(',').next())
                .and_then(|x| x.parse().ok())
                .unwrap_or(0);
        } else if let Some(d) = t.strip_prefix("metadata:").and_then(|x| x.split_once("description=")) {
            // "título, artista, álbum": vírgulas no título são ambíguas; sobra vai para o título
            let mut parts: Vec<&str> = d.1.rsplitn(3, ", ").collect();
            parts.reverse();
            let get = |i: usize| parts.get(i).filter(|v| **v != "null").map(|v| v.to_string()).unwrap_or_default();
            (m.title, m.artist, m.album) = (get(0), get(1), get(2));
        }
    }
    all.retain(|m| m.package != "com.termux" && !m.title.is_empty());
    let i = all.iter().position(|m| m.playing).unwrap_or(0);
    Ok(all.into_iter().nth(i))
}

fn parse_app(s: &str) -> Result<Option<Media>> {
    let v: serde_json::Value = serde_json::from_str(s.trim()).map_err(|e| e.to_string())?;
    let t = |k: &str| v[k].as_str().unwrap_or("").to_string();
    Ok(v.get("package").map(|_| Media {
        package: t("package"),
        playing: v["playing"].as_bool().unwrap_or(false),
        title: t("title"),
        artist: t("artist"),
        album: t("album"),
        position_ms: v["position_ms"].as_i64().unwrap_or(0),
        duration_ms: v["duration_ms"].as_i64().unwrap_or(0),
    }))
}

pub fn info() -> Result<(Option<Media>, Via)> {
    root_then_api(
        || su("dumpsys media_session").and_then(|o| parse_dumpsys(&o)),
        || app("media").and_then(|o| parse_app(&o)),
    )
}

pub fn control(a: Action) -> Result<Via> {
    root_then_api(
        || su(&format!("cmd media_session dispatch {}", a.name())),
        || app(&format!("media-{}", a.name())),
    )
    .map(|r| r.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DUMP: &str = "  Sessions Stack - have 2 sessions:\n    a com.x/a\n      package=com.x\n      state=PlaybackState {state=PAUSED(2), position=5, buffered position=0}\n      metadata: size=3, description=Velha, A, B\n    b com.y/b\n      package=com.y\n      state=PlaybackState {state=3, position=1234, speed=1.0}\n      metadata: size=3, description=Um, dois, Banda, null\n";

    #[test]
    fn escolhe_a_que_toca() {
        let m = parse_dumpsys(DUMP).unwrap().unwrap();
        assert_eq!((m.package.as_str(), m.title.as_str(), m.artist.as_str()), ("com.y", "Um, dois", "Banda"));
        assert_eq!((m.playing, m.position_ms, m.album.as_str()), (true, 1234, ""));
        assert!(parse_dumpsys("lixo").is_err());
    }
}
