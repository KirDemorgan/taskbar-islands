use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as SessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
};
use windows::Storage::Streams::DataReader;
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};

const POLL_PLAYING: Duration = Duration::from_millis(1000);
const POLL_IDLE: Duration = Duration::from_millis(3000);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NowPlaying {
    pub app: String,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub cover: Option<Arc<Vec<u8>>>,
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

    fn same_track(&self, other: &NowPlaying) -> bool {
        self.app == other.app && self.title == other.title && self.artist == other.artist
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Command {
    TogglePlayPause,
    Next,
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

    let mut current: Option<NowPlaying> = None;
    loop {
        let followed = current.as_ref().map(|now| now.app.as_str());
        let session = choose_session(&manager, followed);
        let next = session.as_ref().and_then(|s| read(s, current.as_ref()).ok());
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
                if let Some(session) = &session {
                    execute(session, command);
                }
                std::thread::sleep(Duration::from_millis(150));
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

fn execute(session: &Session, command: Command) {
    let result = match command {
        Command::TogglePlayPause => session.TryTogglePlayPauseAsync(),
        Command::Next => session.TrySkipNextAsync(),
    };
    if let Err(error) = result.and_then(|op| op.join()) {
        eprintln!("SMTC command {command:?} failed: {error}");
    }
}

fn read(session: &Session, previous: Option<&NowPlaying>) -> windows::core::Result<NowPlaying> {
    let properties = session.TryGetMediaPropertiesAsync()?.join()?;
    let playing = session.GetPlaybackInfo()?.PlaybackStatus()? == PlaybackStatus::Playing;
    let mut now = NowPlaying {
        app: session.SourceAppUserModelId()?.to_string(),
        title: properties.Title()?.to_string(),
        artist: properties.Artist()?.to_string(),
        playing,
        cover: None,
    };

    now.cover = match previous {
        Some(previous) if previous.same_track(&now) && previous.cover.is_some() => {
            previous.cover.clone()
        }
        _ => read_cover(&properties).ok().map(Arc::new),
    };
    Ok(now)
}

fn read_cover(
    properties: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionMediaProperties,
) -> windows::core::Result<Vec<u8>> {
    let stream = properties.Thumbnail()?.OpenReadAsync()?.join()?;
    let size = stream.Size()? as u32;
    let reader = DataReader::CreateDataReader(&stream)?;
    reader.LoadAsync(size)?.join()?;
    let mut bytes = vec![0u8; size as usize];
    reader.ReadBytes(&mut bytes)?;
    Ok(bytes)
}
