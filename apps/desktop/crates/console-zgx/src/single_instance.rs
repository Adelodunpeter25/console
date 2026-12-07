/// A second Console opens no useful window: it would fight the first over the
/// OAuth loopback port and double the session subscriptions.
pub struct InstanceGuard {
    #[cfg(unix)]
    _lock: Option<std::fs::File>,
    #[cfg(windows)]
    mutex: windows_sys::Win32::Foundation::HANDLE,
    #[cfg(not(any(unix, windows)))]
    _private: (),
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            if self.mutex != 0 {
                windows_sys::Win32::Foundation::CloseHandle(self.mutex);
            }
        }
    }
}

pub fn acquire() -> Option<InstanceGuard> {
    #[cfg(unix)]
    return unix::acquire();
    #[cfg(windows)]
    return windows::acquire();
    #[cfg(not(any(unix, windows)))]
    return Some(InstanceGuard { _private: () });
}

#[cfg(unix)]
mod unix {
    use super::InstanceGuard;
    use std::{fs::OpenOptions, os::unix::io::AsRawFd, path::PathBuf};

    pub fn acquire() -> Option<InstanceGuard> {
        let dir = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let path = dir.join("console-zgx.lock");
        let file = match OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&path)
        {
            Ok(file) => file,
            Err(error) => {
                eprintln!("no single-instance lock at {}: {error}", path.display());
                return Some(InstanceGuard { _lock: None });
            }
        };

        let result = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if result == 0 {
            return Some(InstanceGuard { _lock: Some(file) });
        }
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() == Some(libc::EWOULDBLOCK) {
            return None;
        }
        eprintln!("could not lock {}: {error}", path.display());
        Some(InstanceGuard { _lock: Some(file) })
    }
}

#[cfg(windows)]
mod windows {
    use super::InstanceGuard;
    use windows_sys::Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE},
        System::Threading::CreateMutexW,
    };

    pub fn acquire() -> Option<InstanceGuard> {
        let name: Vec<u16> = "Local\\Console.Zgx.SingleInstance"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mutex: HANDLE = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        if mutex == 0 {
            eprintln!(
                "no single-instance mutex: {}",
                std::io::Error::last_os_error()
            );
            return Some(InstanceGuard { mutex });
        }
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            unsafe { CloseHandle(mutex) };
            return None;
        }
        Some(InstanceGuard { mutex })
    }
}
