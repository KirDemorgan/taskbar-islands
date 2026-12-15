//! Looks up installed apps by AppUserModelID through `shell:AppsFolder`, the
//! same catalogue the Start menu uses.

use std::path::PathBuf;

use windows::Win32::Storage::EnhancedStorage::PKEY_Link_TargetParsingPath;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{IShellItem2, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY};
use windows::core::{HSTRING, PWSTR};

pub fn executable(app_id: &str) -> Option<PathBuf> {
    let item = shell_item(app_id)?;
    let target = unsafe { item.GetString(&PKEY_Link_TargetParsingPath) }.ok()?;
    let path = take_string(target).map(PathBuf::from)?;
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        .then_some(path)
}

pub fn display_name(app_id: &str) -> Option<String> {
    let item = shell_item(app_id)?;
    let name = unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) }.ok()?;
    take_string(name).filter(|name| !name.is_empty())
}

fn shell_item(app_id: &str) -> Option<IShellItem2> {
    let parsing_name = HSTRING::from(format!("shell:AppsFolder\\{app_id}"));
    unsafe { SHCreateItemFromParsingName(&parsing_name, None) }.ok()
}

fn take_string(value: PWSTR) -> Option<String> {
    let text = unsafe { value.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(value.as_ptr() as _)) };
    text
}
