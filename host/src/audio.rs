//! Per-application volume through WASAPI audio sessions.
//!
//! SMTC identifies a player by its AppUserModelID, audio sessions by process id.
//! Sessions are matched by the player's executable path; when the app is not in
//! the Start menu catalogue, by executable name.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Media::Audio::{
    IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, ISimpleAudioVolume,
    MMDeviceEnumerator, eMultimedia, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::core::{GUID, Interface, PWSTR};

#[derive(Default)]
pub struct AppVolumes {
    executables: HashMap<String, Option<PathBuf>>,
}

impl AppVolumes {
    pub fn level(&mut self, app_id: &str) -> Option<f32> {
        let sessions = self.sessions_of(app_id);
        sessions
            .first()
            .and_then(|volume| unsafe { volume.GetMasterVolume() }.ok())
    }

    pub fn set_level(&mut self, app_id: &str, level: f32) {
        let level = level.clamp(0.0, 1.0);
        for volume in self.sessions_of(app_id) {
            if let Err(error) = unsafe { volume.SetMasterVolume(level, &GUID::zeroed()) } {
                eprintln!("SetMasterVolume failed for {app_id}: {error}");
            }
        }
    }

    fn sessions_of(&mut self, app_id: &str) -> Vec<ISimpleAudioVolume> {
        let executable = self
            .executables
            .entry(app_id.to_owned())
            .or_insert_with(|| crate::apps::executable(app_id))
            .clone();

        audio_sessions()
            .into_iter()
            .filter(|(path, _)| matches_app(path, app_id, executable.as_deref()))
            .map(|(_, volume)| volume)
            .collect()
    }
}

fn matches_app(session_path: &Path, app_id: &str, executable: Option<&Path>) -> bool {
    if let Some(executable) = executable {
        return paths_equal(session_path, executable);
    }
    session_path
        .file_stem()
        .is_some_and(|stem| stem.to_string_lossy().eq_ignore_ascii_case(app_id))
}

fn paths_equal(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

fn audio_sessions() -> Vec<(PathBuf, ISimpleAudioVolume)> {
    let mut result = Vec::new();
    let Ok(sessions) = (unsafe {
        CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
            .and_then(|devices| devices.GetDefaultAudioEndpoint(eRender, eMultimedia))
            .and_then(|device| device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None))
            .and_then(|manager| manager.GetSessionEnumerator())
    }) else {
        return result;
    };

    let count = unsafe { sessions.GetCount() }.unwrap_or(0);
    for index in 0..count {
        let Ok(control) = (unsafe { sessions.GetSession(index) }) else {
            continue;
        };
        let Ok(control) = control.cast::<IAudioSessionControl2>() else {
            continue;
        };
        let Some(path) = unsafe { control.GetProcessId() }.ok().and_then(process_path) else {
            continue;
        };
        if let Ok(volume) = control.cast::<ISimpleAudioVolume>() {
            result.push((path, volume));
        }
    }
    result
}

fn process_path(pid: u32) -> Option<PathBuf> {
    if pid == 0 {
        return None;
    }
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buffer = [0u16; 1024];
        let mut length = buffer.len() as u32;
        let result = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        );
        let _ = CloseHandle(process);
        result.ok()?;
        Some(PathBuf::from(String::from_utf16_lossy(&buffer[..length as usize])))
    }
}
