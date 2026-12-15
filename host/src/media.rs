use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::Media::MediaPlaybackAutoRepeatMode;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as SessionManager,
    GlobalSystemMediaTransportControlsSessionMediaProperties as MediaProperties,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
};
use windows::Storage::Streams::DataReader;
use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};

use crate::audio::AppVolumes;

const POLL_PLAYING: Duration = Duration::from_millis(1000);
const POLL_IDLE: Duration = Duration::from_millis(3000);
const SETTLE_AFTER_COMMAND: Duration = Duration::from_millis(150);
const TICKS_PER_SECOND: f64 = 10_000_000.0;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NowPlaying {
    pub app: String,
    pub app_name: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub playing: bool,
    pub cover: Option<Arc<Vec<u8>>>,
    pub timeline: Option<Timeline>,
    pub volume: Option<f32>,
    /// `None` when the player does not let others change it.
    pub shuffle: Option<bool>,
    pub repeat: Option<Repeat>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repeat {
    Off,
    Track,
    List,
}

impl Repeat {
    pub fn next(self) -> Self {
        match self {
            Repeat::Off => Repeat::List,
            Repeat::List => Repeat::Track,
            Repeat::Track => Repeat::Off,
        }
    }

    fn to_smtc(self) -> MediaPlaybackAutoRepeatMode {
        match self {
            Repeat::Off => MediaPlaybackAutoRepeatMode::None,
            Repeat::Track => MediaPlaybackAutoRepeatMode::Track,
            Repeat::List => MediaPlaybackAutoRepeatMode::List,
        }
    }

    fn from_smtc(mode: MediaPlaybackAutoRepeatMode) -> Self {
        match mode {
            MediaPlaybackAutoRepeatMode::Track => Repeat::Track,
            MediaPlaybackAutoRepeatMode::List => Repeat::List,
            _ => Repeat::Off,
        }
    }
}

/// Playback position as reported by the player, captured at `captured_at`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timeline {
    pub position: Duration,
    pub duration: Duration,
    pub captured_at: Instant,
}

impl Timeline {
    pub fn position_now(&self, playing: bool) -> Duration {
        let position = if playing {
            self.position + self.captured_at.elapsed()
        } else {
            self.position
        };
        position.min(self.duration)
    }
}

impl NowPlaying {
    pub fn label(&self) -> String {
        match (self.artist.is_empty(), self.title.is_empty()) {
            (false, false) => format!("{} — {}", self.artist, self.title),
            (true, false) => self.title.clone(),
            (false, true) => self.artist.clone(),
            (true, true) => String::new(),
        }
    }

    /// Identifies the track, so views can restart their change animation when it differs.
    pub fn track_key(&self) -> usize {
        let mut hasher = DefaultHasher::new();
        (&self.app, &self.title, &self.artist).hash(&mut hasher);
        hasher.finish() as usize
    }

    pub fn same_track(&self, other: &NowPlaying) -> bool {
        self.app == other.app && self.title == other.title && self.artist == other.artist
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Command {
    TogglePlayPause,
    Next,
    Previous,
    Seek(Duration),
    SetVolume(f32),
    SetShuffle(bool),
    SetRepeat(Repeat),
}

/// Owns the SMTC connection on a dedicated MTA thread, because WinRT async
/// operations are completed there with blocking `join()` calls.
pub struct Media {
    state: Arc<Mutex<Option<NowPlaying>>>,
    commands: Sender<Command>,
}

impl Media {
    pub fn start() -> Self {
        let state = Arc::new(Mutex::new(None));
        let (commands, receiver) = mpsc::channel();
        let shared = state.clone();
        std::thread::Builder::new()
            .name("smtc".into())
            .spawn(move || run(shared, receiver))
            .expect("spawn smtc thread");
        Self { state, commands }
    }

    pub fn snapshot(&self) -> Option<NowPlaying> {
        self.state.lock().ok()?.clone()
    }

    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }
}

fn run(state: Arc<Mutex<Option<NowPlaying>>>, commands: Receiver<Command>) {
    if let Err(error) = unsafe { RoInitialize(RO_INIT_MULTITHREADED) } {
        eprintln!("RoInitialize failed: {error}");
        return;
    }
    let manager = match SessionManager::RequestAsync().and_then(|op| op.join()) {
        Ok(manager) => manager,
        Err(error) => {
            eprintln!("SMTC unavailable: {error}");
            return;
        }
    };

    let mut volumes = AppVolumes::default();
    let mut current: Option<NowPlaying> = None;
    loop {
        let followed = current.as_ref().map(|now| now.app.as_str());
        let session = choose_session(&manager, followed);
        let next = session
            .as_ref()
            .and_then(|s| read(s, current.as_ref(), &mut volumes).ok());
        if next != current {
            current = next.clone();
            if let Ok(mut slot) = state.lock() {
                *slot = next;
            }
        }

        let interval = match &current {
            Some(now) if now.playing => POLL_PLAYING,
            _ => POLL_IDLE,
        };
        match commands.recv_timeout(interval) {
            Ok(command) => {
                if let (Some(session), Some(now)) = (&session, &current) {
                    execute(session, &now.app, command, &mut volumes);
                }
                std::thread::sleep(SETTLE_AFTER_COMMAND);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Sticks to the player that was shown last. Windows moves its "current session"
/// to another app as soon as the shown one pauses, which would make a second
/// play/pause click resume the wrong player.
fn choose_session(manager: &SessionManager, followed: Option<&str>) -> Option<Session> {
    let sessions: Vec<Session> = manager.GetSessions().ok()?.into_iter().collect();
    let is_playing = |session: &Session| {
        session
            .GetPlaybackInfo()
            .and_then(|info| info.PlaybackStatus())
            .is_ok_and(|status| status == PlaybackStatus::Playing)
    };
    let is_followed = |session: &Session| {
        followed.is_some_and(|app| {
            session
                .SourceAppUserModelId()
                .is_ok_and(|id| id.to_string() == app)
        })
    };

    let followed_session = sessions.iter().find(|s| is_followed(s));
    if let Some(session) = followed_session.filter(|s| is_playing(s)) {
        return Some(session.clone());
    }
    if let Some(session) = sessions.iter().find(|s| is_playing(s)) {
        return Some(session.clone());
    }
    followed_session
        .cloned()
        .or_else(|| manager.GetCurrentSession().ok())
}

fn execute(session: &Session, app: &str, command: Command, volumes: &mut AppVolumes) {
    let result = match command {
        Command::TogglePlayPause => session.TryTogglePlayPauseAsync(),
        Command::Next => session.TrySkipNextAsync(),
        Command::Previous => session.TrySkipPreviousAsync(),
        Command::Seek(position) => {
            let ticks = (position.as_secs_f64() * TICKS_PER_SECOND) as i64;
            session.TryChangePlaybackPositionAsync(ticks)
        }
        Command::SetShuffle(active) => session.TryChangeShuffleActiveAsync(active),
        Command::SetRepeat(mode) => session.TryChangeAutoRepeatModeAsync(mode.to_smtc()),
        Command::SetVolume(level) => {
            volumes.set_level(app, level);
            return;
        }
    };
    if let Err(error) = result.and_then(|op| op.join()) {
        eprintln!("SMTC command {command:?} failed: {error}");
    }
}

fn read(
    session: &Session,
    previous: Option<&NowPlaying>,
    volumes: &mut AppVolumes,
) -> windows::core::Result<NowPlaying> {
    let properties = session.TryGetMediaPropertiesAsync()?.join()?;
    let info = session.GetPlaybackInfo()?;
    let playing = info.PlaybackStatus()? == PlaybackStatus::Playing;
    let controls = info.Controls()?;
    let shuffle = controls
        .IsShuffleEnabled()?
        .then(|| info.IsShuffleActive().and_then(|value| value.Value()).unwrap_or(false));
    let repeat = controls.IsRepeatEnabled()?.then(|| {
        info.AutoRepeatMode()
            .and_then(|value| value.Value())
            .map_or(Repeat::Off, Repeat::from_smtc)
    });
    let app = session.SourceAppUserModelId()?.to_string();
    let app_name = match previous {
        Some(previous) if previous.app == app => previous.app_name.clone(),
        _ => crate::apps::display_name(&app).unwrap_or_else(|| app.clone()),
    };
    let mut now = NowPlaying {
        volume: volumes.level(&app),
        app,
        app_name,
        title: properties.Title()?.to_string(),
        artist: properties.Artist()?.to_string(),
        album: properties.AlbumTitle()?.to_string(),
        playing,
        cover: None,
        timeline: read_timeline(session, playing),
        shuffle,
        repeat,
    };

    now.cover = match previous {
        Some(previous) if previous.same_track(&now) && previous.cover.is_some() => {
            previous.cover.clone()
        }
        _ => read_cover(&properties).ok().map(Arc::new),
    };
    Ok(now)
}

/// SMTC reports the position as of `LastUpdatedTime`; players update it only on
/// seeks and state changes, so the time since then is added while playing.
fn read_timeline(session: &Session, playing: bool) -> Option<Timeline> {
    let timeline = session.GetTimelineProperties().ok()?;
    let start = timeline.StartTime().ok()?.Duration;
    let end = timeline.EndTime().ok()?.Duration;
    let position = timeline.Position().ok()?.Duration;
    let updated = timeline.LastUpdatedTime().ok()?.UniversalTime;
    if end <= start {
        return None;
    }

    let mut position_ticks = position - start;
    if playing {
        position_ticks += (now_ticks() - updated).max(0);
    }
    let to_duration = |ticks: i64| Duration::from_secs_f64(ticks.max(0) as f64 / TICKS_PER_SECOND);
    let duration = to_duration(end - start);
    Some(Timeline {
        position: to_duration(position_ticks).min(duration),
        duration,
        captured_at: Instant::now(),
    })
}

fn now_ticks() -> i64 {
    let time = unsafe { GetSystemTimePreciseAsFileTime() };
    ((time.dwHighDateTime as i64) << 32) | time.dwLowDateTime as i64
}

fn read_cover(properties: &MediaProperties) -> windows::core::Result<Vec<u8>> {
    let stream = properties.Thumbnail()?.OpenReadAsync()?.join()?;
    let size = stream.Size()? as u32;
    let reader = DataReader::CreateDataReader(&stream)?;
    reader.LoadAsync(size)?.join()?;
    let mut bytes = vec![0u8; size as usize];
    reader.ReadBytes(&mut bytes)?;
    Ok(bytes)
}
