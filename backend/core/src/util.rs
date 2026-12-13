use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// "1.5 GB", "320 KB", "12 B" (decimal units, like Windows Explorer shows for speeds).
pub fn format_bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1000.0 && u < UNITS.len() - 1 {
        v /= 1000.0;
        u += 1;
    }
    if u == 0 {
        format!("{n} B")
    } else if v >= 100.0 {
        format!("{v:.0} {}", UNITS[u])
    } else if v >= 10.0 {
        format!("{v:.1} {}", UNITS[u])
    } else {
        format!("{v:.2} {}", UNITS[u])
    }
}

pub fn format_speed(bytes_per_sec: f64) -> String {
    if bytes_per_sec <= 0.0 {
        return "—".into();
    }
    format!("{}/s", format_bytes(bytes_per_sec as u64))
}

pub fn format_eta(secs: f64) -> String {
    if !secs.is_finite() || secs <= 0.0 {
        return String::new();
    }
    let s = secs.round() as u64;
    if s < 60 {
        format!("{s}s left")
    } else if s < 3600 {
        format!("{}m {}s left", s / 60, s % 60)
    } else {
        format!("{}h {}m left", s / 3600, (s % 3600) / 60)
    }
}

/// Two-letter avatar text for a device name.
pub fn initials(name: &str) -> String {
    let words: Vec<&str> = name
        .split(|c: char| c.is_whitespace() || c == '-' || c == '_')
        .filter(|w| !w.is_empty())
        .collect();
    let mut out = String::new();
    for w in words.iter().take(2) {
        if let Some(c) = w.chars().next() {
            out.extend(c.to_uppercase());
        }
    }
    if out.is_empty() {
        out.push('?');
    }
    out
}

static DEVICE_NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// The default device name, on systems where only the app's host knows (Android).
pub fn set_default_device_name(name: String) {
    let _ = DEVICE_NAME.set(name);
}

pub fn default_device_name() -> String {
    if let Some(name) = DEVICE_NAME.get() {
        return name.clone();
    }
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .map(|n| {
            // COMPUTERNAME is upper-case; make it friendlier.
            let lower = n.to_lowercase();
            let mut c = lower.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => "My PC".into(),
            }
        })
        .unwrap_or_else(|_| "My PC".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes() {
        assert_eq!(format_bytes(12), "12 B");
        assert_eq!(format_bytes(1_500_000), "1.50 MB");
        assert_eq!(format_bytes(25_000_000_000), "25.0 GB");
    }

    #[test]
    fn initials_work() {
        assert_eq!(initials("Office Laptop"), "OL");
        assert_eq!(initials("work-pc"), "WP");
        assert_eq!(initials("desktop"), "D");
        assert_eq!(initials(""), "?");
    }
}

/// Free space available to this user on the volume holding `path`, if known.
#[cfg(windows)]
pub fn free_space(path: &std::path::Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut avail = 0u64;
    let ok = unsafe {
        windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut avail,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(avail)
}

#[cfg(unix)]
#[allow(clippy::unnecessary_cast)] // the field types differ between 32- and 64-bit
pub fn free_space(path: &std::path::Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: an all-zero statvfs is valid, and `c` outlives the call.
    unsafe {
        let mut st: libc::statvfs = std::mem::zeroed();
        (libc::statvfs(c.as_ptr(), &mut st) == 0).then(|| st.f_bavail as u64 * st.f_frsize as u64)
    }
}

/// Total size of files under `paths`, counting stops once it reaches `limit`.
pub fn total_size_up_to(paths: &[std::path::PathBuf], limit: u64) -> u64 {
    fn walk(p: &std::path::Path, acc: &mut u64, limit: u64) {
        if *acc >= limit {
            return;
        }
        for file in crate::transfer::handles::folder(p).unwrap_or_default() {
            walk(&p.join(file), acc, limit);
        }
        if let Some(h) = crate::transfer::handles::get(p) {
            *acc += h.size;
            return;
        }
        match std::fs::metadata(p) {
            Ok(m) if m.is_dir() => {
                if let Ok(rd) = std::fs::read_dir(p) {
                    for e in rd.flatten() {
                        walk(&e.path(), acc, limit);
                    }
                }
            }
            Ok(m) => *acc += m.len(),
            Err(_) => {}
        }
    }
    let mut acc = 0;
    for p in paths {
        walk(p, &mut acc, limit);
    }
    acc
}
