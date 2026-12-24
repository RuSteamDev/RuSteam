//! Windows helpers for console-less operation: message boxes and a single-instance guard.
//! On non-Windows platforms these functions provide harmless fallback behavior.

/// Yes/No question. Returns `false` when there is no window (non-Windows).
pub fn ask_yes_no(title: &str, text: &str) -> bool {
    imp::ask_yes_no(title, text)
}

/// Information/warning box.
pub fn show_message(title: &str, text: &str) {
    imp::show_message(title, text);
}

/// Opens an `https` URL in the default browser. `explorer.exe <url>` is not used: it splits its
/// command line at `=` and `,`, so a URL with a query string opens the Documents folder instead.
pub fn open_in_browser(url: &str) -> std::io::Result<()> {
    if !url.starts_with("https://") {
        return Err(std::io::Error::other("only https URLs can be opened"));
    }
    imp::open_in_browser(url)
}

/// Lock that ensures only one RuSteam instance runs per user session.
/// The lock is released on drop (or when the process exits).
pub struct SingleInstance {
    _guard: imp::Guard,
}

/// Tries to acquire the lock; returns `None` if another instance is already running.
pub fn acquire_single_instance(name: &str) -> Option<SingleInstance> {
    imp::acquire(name).map(|guard| SingleInstance { _guard: guard })
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;

    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        MessageBoxW, IDYES, MB_ICONINFORMATION, MB_ICONQUESTION, MB_OK, MB_TOPMOST, MB_YESNO,
    };

    fn wide(text: &str) -> Vec<u16> {
        std::ffi::OsStr::new(text)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    pub fn ask_yes_no(title: &str, text: &str) -> bool {
        let (title, text) = (wide(title), wide(text));
        // SAFETY: Both pointers are NUL-terminated and live for the duration of the call.
        let answer = unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                title.as_ptr(),
                MB_YESNO | MB_ICONQUESTION | MB_TOPMOST,
            )
        };
        answer == IDYES
    }

    pub fn show_message(title: &str, text: &str) {
        let (title, text) = (wide(title), wide(text));
        // SAFETY: Same as above.
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                title.as_ptr(),
                MB_OK | MB_ICONINFORMATION | MB_TOPMOST,
            );
        }
    }

    pub fn open_in_browser(url: &str) -> std::io::Result<()> {
        let (verb, url) = (wide("open"), wide(url));
        // SAFETY: Both strings are NUL-terminated and live for the duration of the call; the other
        // pointers may be null.
        let result = unsafe {
            windows_sys::Win32::UI::Shell::ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                url.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
            )
        };
        // Values of 32 and below are error codes.
        if result as usize <= 32 {
            return Err(std::io::Error::other("Windows could not open the link"));
        }
        Ok(())
    }

    pub struct Guard(*mut c_void);

    // SAFETY: The mutex handle is only closed on drop; it can be moved between threads.
    unsafe impl Send for Guard {}

    impl Drop for Guard {
        fn drop(&mut self) {
            // SAFETY: The handle was obtained from `CreateMutexW` and is closed only once, here.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    pub fn acquire(name: &str) -> Option<Guard> {
        let name = wide(&format!("Local\\{name}"));
        // SAFETY: `name` is NUL-terminated and lives for the duration of the call; the security attributes are null.
        let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        if handle.is_null() {
            return None;
        }
        // SAFETY: Reads the error code of the immediately preceding call.
        let already = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        let guard = Guard(handle);
        (!already).then_some(guard)
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn ask_yes_no(_title: &str, _text: &str) -> bool {
        false
    }

    pub fn show_message(_title: &str, _text: &str) {}

    pub fn open_in_browser(_url: &str) -> std::io::Result<()> {
        Err(std::io::Error::other("Windows only"))
    }

    pub struct Guard;

    pub fn acquire(_name: &str) -> Option<Guard> {
        Some(Guard)
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn only_one_instance_per_name() {
        let name = format!("RuSteamTest{}", std::process::id());
        let first = acquire_single_instance(&name).expect("the first lock should be acquired");
        assert!(
            acquire_single_instance(&name).is_none(),
            "the second instance should be rejected"
        );
        drop(first);
        assert!(
            acquire_single_instance(&name).is_some(),
            "the lock should be acquirable again once released"
        );
    }

    #[test]
    fn different_names_do_not_conflict() {
        let a = acquire_single_instance(&format!("RuSteamA{}", std::process::id()));
        let b = acquire_single_instance(&format!("RuSteamB{}", std::process::id()));
        assert!(a.is_some() && b.is_some());
    }
}
