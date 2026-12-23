use crate::{db::Db, settings};
use super::{MediaCommand, MediaHandle, MediaState, SessionSummary};
use base64::Engine;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use windows::core::{Interface, PWSTR};
use windows::Foundation::TimeSpan;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager_,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Storage::Streams::{Buffer, DataReader, InputStreamOptions};
use windows::Win32::Foundation::{CloseHandle, BOOL};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eMultimedia, eRender, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator,
    ISimpleAudioVolume, MMDeviceEnumerator,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};

pub fn start(app: AppHandle) {
    let (tx, rx) = channel::<MediaCommand>();
    *app.state::<MediaHandle>().tx.lock() = Some(tx);
    std::thread::Builder::new()
        .name("pulse-media".into())
        .spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            Worker::new(app).run(rx);
        })
        .ok();
}

fn app_display_name(aumid: &str) -> String {
    let l = aumid.to_lowercase();
    let known = [
        ("spotify", "Spotify"),
        ("brave", "Brave"),
        ("msedge", "Microsoft Edge"),
        ("edge", "Microsoft Edge"),
        ("chrome", "Google Chrome"),
        ("firefox", "Firefox"),
        ("opera", "Opera"),
        ("vivaldi", "Vivaldi"),
        ("vlc", "VLC"),
        ("zunemusic", "Lecteur multimédia"),
        ("deezer", "Deezer"),
        ("applemusic", "Apple Music"),
        ("itunes", "iTunes"),
        ("tidal", "TIDAL"),
    ];
    for (k, v) in known {
        if l.contains(k) {
            return v.into();
        }
    }
    let base = aumid.rsplit(['\\', '/']).next().unwrap_or(aumid);
    let base = base.split('!').next().unwrap_or(base);
    base.trim_end_matches(".exe").to_string()
}

/// Mots-clés reliant un AUMID de session média à un nom de processus audio.
fn process_keys(aumid: &str) -> Vec<&'static str> {
    let l = aumid.to_lowercase();
    let map: [(&str, &[&str]); 9] = [
        ("spotify", &["spotify"]),
        ("brave", &["brave"]),
        ("msedge", &["msedge"]),
        ("chrome", &["chrome"]),
        ("firefox", &["firefox"]),
        ("opera", &["opera"]),
        ("vivaldi", &["vivaldi"]),
        ("vlc", &["vlc"]),
        ("deezer", &["deezer"]),
    ];
    map.iter().filter(|(k, _)| l.contains(k)).flat_map(|(_, v)| v.iter().copied()).collect()
}

fn ticks_to_ms(t: TimeSpan) -> i64 {
    t.Duration / 10_000
}

/// DateTime WinRT (100 ns depuis 1601) → ms epoch Unix.
fn winrt_to_unix_ms(universal: i64) -> i64 {
    (universal - 116_444_736_000_000_000) / 10_000
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

struct Worker {
    app: AppHandle,
    manager: Option<Manager_>,
    selected: Option<String>,
    last_track_key: String,
    last_thumb: Option<String>,
    last_emitted: MediaState,
    /// Sessions baissées par Jarvis : (identifiant, volume d'origine). Aussi enregistrées, car
    /// Windows retient le volume d'une application : si Pulse s'arrête, il faut le rétablir.
    ducked: Vec<(String, f32)>,
    leftover: Vec<(String, f32)>,
}

const DUCK_KEY: &str = "app.ducked";
const DUCK_TO: f32 = 0.25;

impl Worker {
    fn new(app: AppHandle) -> Self {
        Worker {
            app,
            manager: None,
            selected: None,
            last_track_key: String::new(),
            last_thumb: None,
            last_emitted: MediaState::default(),
            ducked: vec![],
            leftover: vec![],
        }
    }

    fn ensure_manager(&mut self) -> Option<Manager_> {
        if self.manager.is_none() {
            self.manager = Manager_::RequestAsync().ok().and_then(|op| op.get().ok());
        }
        self.manager.clone()
    }

    fn sessions(&mut self) -> Vec<Session> {
        let Some(m) = self.ensure_manager() else { return vec![] };
        match m.GetSessions() {
            Ok(list) => list.into_iter().collect(),
            Err(_) => vec![],
        }
    }

    fn current(&mut self) -> Option<Session> {
        let sessions = self.sessions();
        if let Some(sel) = &self.selected {
            if let Some(s) = sessions.iter().find(|s| s.SourceAppUserModelId().map(|a| a.to_string_lossy() == *sel).unwrap_or(false)) {
                return Some(s.clone());
            }
        }
        let m = self.manager.clone()?;
        if let Ok(s) = m.GetCurrentSession() {
            return Some(s);
        }
        sessions.into_iter().next()
    }

    fn remember_ducked(&self) {
        let _ = settings::set_raw(&self.app.state::<Db>(), DUCK_KEY, &serde_json::json!(self.ducked));
    }

    fn duck(&mut self, on: bool) {
        if !on {
            return self.unduck();
        }
        if !self.ducked.is_empty() {
            return;
        }
        // Seulement ce qui joue vraiment et se déclare comme média : musique, vidéos, navigateurs.
        // Un jeu ne se déclare pas : son volume ne bouge pas.
        let playing: Vec<String> = self
            .sessions()
            .iter()
            .filter(|s| s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).map(|p| p == Status::Playing).unwrap_or(false))
            .filter_map(|s| s.SourceAppUserModelId().ok().map(|h| h.to_string_lossy()))
            .collect();
        let keys: Vec<&str> = playing.iter().flat_map(|a| process_keys(a)).collect();
        if keys.is_empty() {
            return;
        }
        let mut list = vec![];
        for (id, v) in audio_sessions(|name| keys.iter().any(|k| name.contains(k))) {
            let vol = unsafe { v.GetMasterVolume() }.unwrap_or(0.0);
            if vol > 0.05 && !self.ducked.iter().any(|(i, _)| *i == id) {
                self.ducked.push((id, vol));
            }
            if vol > 0.05 {
                list.push((v, vol, vol * DUCK_TO));
            }
        }
        self.remember_ducked();
        fade(&list);
    }

    fn unduck(&mut self) {
        if self.ducked.is_empty() {
            return;
        }
        let saved = std::mem::take(&mut self.ducked);
        let mut list = vec![];
        let mut left = saved.clone();
        for (id, v) in audio_sessions(|_| true) {
            let Some((_, vol)) = saved.iter().find(|(i, _)| *i == id) else { continue };
            left.retain(|(i, _)| *i != id);
            let now = unsafe { v.GetMasterVolume() }.unwrap_or(*vol);
            // Volume changé à la main entre-temps : on le respecte.
            if (now - vol * DUCK_TO).abs() < 0.03 {
                list.push((v, now, *vol));
            }
        }
        fade(&list);
        // Application fermée pendant la baisse : à rétablir à sa prochaine ouverture.
        let _ = settings::set_raw(&self.app.state::<Db>(), DUCK_KEY, &serde_json::json!(left));
        self.leftover = left;
    }

    fn run(mut self, rx: Receiver<MediaCommand>) {
        // Pulse s'est arrêté pendant une baisse : on rétablit les volumes.
        self.ducked = settings::get_raw(&self.app.state::<Db>(), DUCK_KEY).ok().flatten().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
        self.unduck();
        let mut last_poll = Instant::now() - Duration::from_secs(10);
        loop {
            // Personne ne regarde : un simple suivi. Une commande est toujours traitée tout de suite.
            let every = Duration::from_millis(if crate::system::is_on_screen(&self.app) { 900 } else { 3000 });
            match rx.recv_timeout(Duration::from_millis(250)) {
                Ok(cmd) => {
                    if let Err(e) = self.handle(cmd) {
                        log::warn!("media : {e}");
                    }
                    std::thread::sleep(Duration::from_millis(120));
                    self.poll();
                    last_poll = Instant::now();
                }
                Err(RecvTimeoutError::Timeout) => {
                    if last_poll.elapsed() >= every {
                        self.poll();
                        last_poll = Instant::now();
                    }
                }
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
    }

    fn handle(&mut self, cmd: MediaCommand) -> windows::core::Result<()> {
        if let MediaCommand::SelectSession { id } = &cmd {
            self.selected = id.clone();
            self.last_track_key.clear();
            return Ok(());
        }
        if let MediaCommand::Duck { on } = cmd {
            self.duck(on);
            return Ok(());
        }
        if matches!(cmd, MediaCommand::Refresh) {
            self.manager = None;
            self.last_track_key.clear();
            return Ok(());
        }
        let session = self.current();
        let aumid = session
            .as_ref()
            .and_then(|s| s.SourceAppUserModelId().ok())
            .map(|h| h.to_string_lossy())
            .unwrap_or_default();
        match cmd {
            MediaCommand::PlayPause => {
                if let Some(s) = session {
                    s.TryTogglePlayPauseAsync()?.get()?;
                }
            }
            MediaCommand::Play => {
                if let Some(s) = session {
                    s.TryPlayAsync()?.get()?;
                }
            }
            MediaCommand::Pause => {
                if let Some(s) = session {
                    s.TryPauseAsync()?.get()?;
                }
            }
            MediaCommand::Next => {
                if let Some(s) = session {
                    s.TrySkipNextAsync()?.get()?;
                }
            }
            MediaCommand::Previous => {
                if let Some(s) = session {
                    s.TrySkipPreviousAsync()?.get()?;
                }
            }
            MediaCommand::Seek { position_ms } => {
                if let Some(s) = session {
                    s.TryChangePlaybackPositionAsync(position_ms.max(0) * 10_000)?.get()?;
                }
            }
            MediaCommand::SetVolume { value } => {
                set_volume(&aumid, value.clamp(0.0, 1.0));
            }
            MediaCommand::ToggleMute => {
                toggle_mute(&aumid);
            }
            _ => {}
        }
        Ok(())
    }

    fn poll(&mut self) {
        if !self.leftover.is_empty() && self.ducked.is_empty() {
            self.ducked = std::mem::take(&mut self.leftover);
            self.unduck();
        }
        let state = self.read_state().unwrap_or_else(|e| MediaState {
            supported: true,
            error: Some(format!("Lecture de la session impossible : {e}")),
            ..Default::default()
        });
        let handle = self.app.state::<MediaHandle>();
        *handle.state.lock() = state.clone();
        // On n'émet que si quelque chose a changé (hors horodatage).
        let mut a = state.clone();
        let mut b = self.last_emitted.clone();
        a.position_updated_at = None;
        b.position_updated_at = None;
        if a != b {
            let _ = self.app.emit("media://state", &state);
            self.last_emitted = state;
        }
    }

    fn read_state(&mut self) -> windows::core::Result<MediaState> {
        let all = self.sessions();
        let mut summaries = vec![];
        for s in &all {
            let aumid = s.SourceAppUserModelId().map(|h| h.to_string_lossy()).unwrap_or_default();
            let title = s
                .TryGetMediaPropertiesAsync()
                .and_then(|op| op.get())
                .and_then(|p| p.Title())
                .map(|h| h.to_string_lossy())
                .unwrap_or_default();
            let playing = s
                .GetPlaybackInfo()
                .and_then(|i| i.PlaybackStatus())
                .map(|st| st == Status::Playing)
                .unwrap_or(false);
            summaries.push(SessionSummary { id: aumid.clone(), app_name: app_display_name(&aumid), title, playing });
        }

        let Some(session) = self.current() else {
            let (volume, muted, scope) = read_volume("");
            return Ok(MediaState {
                supported: true,
                active: false,
                sessions: summaries,
                volume,
                muted,
                volume_scope: scope,
                status: "closed".into(),
                ..Default::default()
            });
        };

        let aumid = session.SourceAppUserModelId()?.to_string_lossy();
        let props = session.TryGetMediaPropertiesAsync()?.get()?;
        let title = props.Title().map(|h| h.to_string_lossy()).unwrap_or_default();
        let artist = props.Artist().map(|h| h.to_string_lossy()).unwrap_or_default();
        let album = props.AlbumTitle().map(|h| h.to_string_lossy()).unwrap_or_default();

        let info = session.GetPlaybackInfo()?;
        let status = match info.PlaybackStatus()? {
            Status::Playing => "playing",
            Status::Paused => "paused",
            Status::Stopped => "stopped",
            Status::Changing => "changing",
            Status::Closed => "closed",
            _ => "unknown",
        };
        let controls = info.Controls()?;

        let tl = session.GetTimelineProperties()?;
        let start = ticks_to_ms(tl.StartTime()?);
        let end = ticks_to_ms(tl.EndTime()?);
        let pos = ticks_to_ms(tl.Position()?);
        let updated = winrt_to_unix_ms(tl.LastUpdatedTime()?.UniversalTime);
        let has_timeline = end > start;

        let track_key = format!("{aumid}|{title}|{artist}|{album}");
        if track_key != self.last_track_key {
            self.last_track_key = track_key;
            self.last_thumb = read_thumbnail(&props);
        }

        let (volume, muted, scope) = read_volume(&aumid);
        Ok(MediaState {
            supported: true,
            active: true,
            session_id: aumid.clone(),
            app_id: aumid.clone(),
            app_name: app_display_name(&aumid),
            title,
            artist,
            album,
            status: status.into(),
            position_ms: if has_timeline { Some(pos - start) } else { None },
            duration_ms: if has_timeline { Some(end - start) } else { None },
            position_updated_at: if has_timeline { Some(if updated > 0 { updated } else { now_ms() }) } else { None },
            can_play: controls.IsPlayEnabled().unwrap_or(false),
            can_pause: controls.IsPauseEnabled().unwrap_or(false),
            can_next: controls.IsNextEnabled().unwrap_or(false),
            can_previous: controls.IsPreviousEnabled().unwrap_or(false),
            can_seek: controls.IsPlaybackPositionEnabled().unwrap_or(false),
            thumbnail: self.last_thumb.clone(),
            volume,
            muted,
            volume_scope: scope,
            sessions: summaries,
            error: None,
        })
    }
}

fn read_thumbnail(
    props: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionMediaProperties,
) -> Option<String> {
    let r = (|| -> windows::core::Result<String> {
        let reference = props.Thumbnail()?;
        let stream = reference.OpenReadAsync()?.get()?;
        let size = stream.Size()? as u32;
        if size == 0 || size > 8 * 1024 * 1024 {
            return Err(windows::Win32::Foundation::E_FAIL.into());
        }
        let buffer = Buffer::Create(size)?;
        let read = stream.ReadAsync(&buffer, size, InputStreamOptions::None)?.get()?;
        let len = read.Length()?;
        let reader = DataReader::FromBuffer(&read)?;
        let mut bytes = vec![0u8; len as usize];
        reader.ReadBytes(&mut bytes)?;
        let mime = stream.ContentType().map(|h| h.to_string_lossy()).unwrap_or_default();
        let mime = if mime.starts_with("image/") { mime } else { "image/png".to_string() };
        Ok(format!("data:{};base64,{}", mime, base64::engine::general_purpose::STANDARD.encode(bytes)))
    })();
    r.ok()
}

// ---------- Volume (Core Audio) ----------

fn process_name(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(h);
        if !ok {
            return None;
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        Some(path.rsplit('\\').next().unwrap_or(&path).to_lowercase())
    }
}

/// Volumes des sessions audio correspondant à l'application de la session média.
fn app_volumes(aumid: &str) -> Vec<ISimpleAudioVolume> {
    let keys = process_keys(aumid);
    if keys.is_empty() {
        return vec![];
    }
    audio_sessions(|name| keys.iter().any(|k| name.contains(k))).into_iter().map(|(_, v)| v).collect()
}

/// Sessions du mélangeur dont le programme convient : (identifiant stable, volume).
fn audio_sessions(wanted: impl Fn(&str) -> bool) -> Vec<(String, ISimpleAudioVolume)> {
    let mut out = vec![];
    unsafe {
        let Ok(enumerator) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else { return out };
        let Ok(device) = enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia) else { return out };
        let Ok(mgr) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { return out };
        let Ok(list) = mgr.GetSessionEnumerator() else { return out };
        let n = list.GetCount().unwrap_or(0);
        for i in 0..n {
            let Ok(ctl) = list.GetSession(i) else { continue };
            let Ok(ctl2) = ctl.cast::<IAudioSessionControl2>() else { continue };
            let pid = ctl2.GetProcessId().unwrap_or(0);
            if pid == 0 {
                continue;
            }
            let Some(name) = process_name(pid) else { continue };
            if !wanted(&name) {
                continue;
            }
            let id = ctl2
                .GetSessionIdentifier()
                .map(|p| {
                    let id = p.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(p.0 as *const _));
                    id
                })
                .unwrap_or_default();
            if let Ok(v) = ctl.cast::<ISimpleAudioVolume>() {
                out.push((id, v));
            }
        }
    }
    out
}

/// Changement de volume en douceur (environ 150 ms).
fn fade(list: &[(ISimpleAudioVolume, f32, f32)]) {
    for step in 1..=6 {
        let k = step as f32 / 6.0;
        for (v, from, to) in list {
            unsafe {
                let _ = v.SetMasterVolume((from + (to - from) * k).clamp(0.0, 1.0), std::ptr::null());
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn endpoint_volume() -> Option<IAudioEndpointVolume> {
    unsafe {
        let enumerator = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?;
        device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok()
    }
}

fn read_volume(aumid: &str) -> (Option<f32>, Option<bool>, Option<String>) {
    unsafe {
        let apps = app_volumes(aumid);
        if let Some(v) = apps.first() {
            return (
                v.GetMasterVolume().ok(),
                v.GetMute().ok().map(|b| b.as_bool()),
                Some("app".into()),
            );
        }
        if let Some(ep) = endpoint_volume() {
            return (
                ep.GetMasterVolumeLevelScalar().ok(),
                ep.GetMute().ok().map(|b| b.as_bool()),
                Some("system".into()),
            );
        }
    }
    (None, None, None)
}

fn set_volume(aumid: &str, value: f32) {
    unsafe {
        let apps = app_volumes(aumid);
        if !apps.is_empty() {
            for v in apps {
                let _ = v.SetMasterVolume(value, std::ptr::null());
            }
            return;
        }
        if let Some(ep) = endpoint_volume() {
            let _ = ep.SetMasterVolumeLevelScalar(value, std::ptr::null());
        }
    }
}

fn toggle_mute(aumid: &str) {
    unsafe {
        let apps = app_volumes(aumid);
        if let Some(first) = apps.first() {
            let muted = first.GetMute().map(|b| b.as_bool()).unwrap_or(false);
            for v in &apps {
                let _ = v.SetMute(BOOL::from(!muted), std::ptr::null());
            }
            return;
        }
        if let Some(ep) = endpoint_volume() {
            let muted = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
            let _ = ep.SetMute(BOOL::from(!muted), std::ptr::null());
        }
    }
}

