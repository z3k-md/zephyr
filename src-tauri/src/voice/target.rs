//! Where a dictation's words go.

/// The app a dictation is aimed at: the window in front on Windows, the app in front on
/// macOS. A missing one matches nothing, so the words are copied instead of pasted into
/// whatever happens to be in front.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Target(isize);

impl Target {
    pub(crate) const fn none() -> Self {
        Self(0)
    }

    /// What is in front right now.
    pub(crate) fn current() -> Self {
        #[cfg(windows)]
        {
            use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
            // SAFETY: a snapshot of the foreground window. An empty handle is "no target".
            let hwnd = unsafe { GetForegroundWindow() };
            Self(if hwnd.0.is_null() { 0 } else { hwnd.0 as isize })
        }
        #[cfg(target_os = "macos")]
        {
            Self(crate::clipboard::frontmost_pid().unwrap_or(0) as isize)
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            Self::none()
        }
    }

    pub(crate) fn same_as(&self, other: &Self) -> bool {
        self.0 != 0 && self.0 == other.0
    }

    /// A made-up app, for tests. No two ids are the same app.
    #[cfg(test)]
    pub(super) fn app(id: isize) -> Self {
        Self(id)
    }

    /// The window's handle, or 0 for no target.
    #[cfg(windows)]
    pub(crate) fn window(&self) -> isize {
        self.0
    }
}
