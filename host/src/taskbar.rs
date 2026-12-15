use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GWL_EXSTYLE, GWL_STYLE, GetParent, GetWindowLongPtrW, GetWindowRect, HWND_TOP,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetParent, SetWindowLongPtrW, SetWindowPos,
    WS_CAPTION, WS_CHILD, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME, WS_VISIBLE,
};
use windows::core::w;

#[derive(Debug, Clone, Copy)]
pub struct Taskbar {
    hwnd: isize,
    rect: (i32, i32, i32, i32),
}

impl Taskbar {
    pub fn primary() -> Option<Self> {
        let hwnd = unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.ok()?;
        let mut rect = RECT::default();
        unsafe { GetWindowRect(hwnd, &mut rect) }.ok()?;
        Some(Self {
            hwnd: hwnd.0 as isize,
            rect: (rect.left, rect.top, rect.right, rect.bottom),
        })
    }

    pub fn screen_top(&self) -> i32 {
        self.rect.1
    }

    fn hwnd(&self) -> HWND {
        HWND(self.hwnd as *mut _)
    }

    fn height(&self) -> i32 {
        self.rect.3 - self.rect.1
    }

    /// Turns a top-level window into a child of the taskbar and places it at `left`
    /// (logical pixels), vertically centred.
    pub fn embed(
        &self,
        window: HWND,
        left: f32,
        width: f32,
        height: f32,
        scale: f32,
    ) -> windows::core::Result<String> {
        let x = (left * scale).round() as i32;
        let w = (width * scale).round() as i32;
        let h = (height * scale).round() as i32;
        let y = (self.height() - h) / 2;

        unsafe {
            let style = GetWindowLongPtrW(window, GWL_STYLE) as u32;
            let removed = WS_POPUP.0
                | WS_CAPTION.0
                | WS_THICKFRAME.0
                | WS_SYSMENU.0
                | WS_MINIMIZEBOX.0
                | WS_MAXIMIZEBOX.0;
            let style = (style & !removed) | WS_CHILD.0 | WS_VISIBLE.0;
            SetWindowLongPtrW(window, GWL_STYLE, style as isize);

            let ex_style = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32;
            let ex_style = (ex_style & !(WS_EX_APPWINDOW.0 | WS_EX_TOPMOST.0))
                | WS_EX_TOOLWINDOW.0
                | WS_EX_NOACTIVATE.0;
            SetWindowLongPtrW(window, GWL_EXSTYLE, ex_style as isize);

            SetParent(window, Some(self.hwnd()))?;
            SetWindowPos(
                window,
                Some(HWND_TOP),
                x,
                y,
                w,
                h,
                SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )?;

            let parent = GetParent(window).map(|p| p.0 as isize).unwrap_or(0);
            let mut rect = RECT::default();
            GetWindowRect(window, &mut rect)?;
            Ok(format!(
                "hwnd={:X} parent={:X} (taskbar {:X}) scale={scale} client=({x},{y},{w}x{h}) screen=({},{},{},{})",
                window.0 as isize,
                parent,
                self.hwnd,
                rect.left,
                rect.top,
                rect.right,
                rect.bottom
            ))
        }
    }
}
