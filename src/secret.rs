//! Keeps the API key and login unreadable to other accounts on the computer. Windows encrypts them
//! for the signed in user. Elsewhere the file is readable by its owner only.

const MARK: &str = "dpapi:";

#[cfg(windows)]
mod sys {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    #[repr(C)]
    struct Blob {
        len: u32,
        data: *mut u8,
    }

    #[link(name = "crypt32")]
    extern "system" {
        fn CryptProtectData(
            input: *const Blob,
            name: *const u16,
            entropy: *const Blob,
            reserved: *mut c_void,
            prompt: *mut c_void,
            flags: u32,
            out: *mut Blob,
        ) -> i32;
        fn CryptUnprotectData(
            input: *const Blob,
            name: *mut *mut u16,
            entropy: *const Blob,
            reserved: *mut c_void,
            prompt: *mut c_void,
            flags: u32,
            out: *mut Blob,
        ) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(p: *mut c_void) -> *mut c_void;
    }

    const NO_UI: u32 = 1;

    pub fn run(data: &[u8], lock: bool) -> Option<Vec<u8>> {
        let input = Blob { len: u32::try_from(data.len()).ok()?, data: data.as_ptr().cast_mut() };
        let mut out = Blob { len: 0, data: null_mut() };
        // Safety: both blobs outlive the call, Windows only reads the input, and the output it
        // allocates is copied before it is freed.
        unsafe {
            let ok = if lock {
                CryptProtectData(&input, null(), null(), null_mut(), null_mut(), NO_UI, &mut out)
            } else {
                CryptUnprotectData(&input, null_mut(), null(), null_mut(), null_mut(), NO_UI, &mut out)
            };
            if ok == 0 || out.data.is_null() {
                return None;
            }
            let v = std::slice::from_raw_parts(out.data, out.len as usize).to_vec();
            LocalFree(out.data.cast());
            Some(v)
        }
    }
}

#[cfg(not(windows))]
mod sys {
    pub fn run(_: &[u8], _: bool) -> Option<Vec<u8>> {
        None
    }
}

/// Encrypts when the system offers it, otherwise returns the text as it is.
pub fn seal(text: &str) -> String {
    sys::run(text.as_bytes(), true).map_or_else(
        || text.to_string(),
        |v| format!("{MARK}{}", v.iter().map(|b| format!("{b:02x}")).collect::<String>()),
    )
}

pub fn open(text: &str) -> Option<String> {
    let Some(hex) = text.trim().strip_prefix(MARK) else {
        return Some(text.to_string());
    };
    let bytes: Option<Vec<u8>> =
        (0..hex.len() / 2).map(|i| u8::from_str_radix(hex.get(2 * i..2 * i + 2)?, 16).ok()).collect();
    String::from_utf8(sys::run(&bytes?, false)?).ok()
}

pub fn is_sealed(text: &str) -> bool {
    text.trim().starts_with(MARK)
}

/// Random text that is safe in a URL.
pub fn random(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    getrandom::fill(&mut b).expect("the system has no random numbers");
    base64url(&b)
}

pub fn base64url(b: &[u8]) -> String {
    crate::util::base64(b).replace('+', "-").replace('/', "_").trim_end_matches('=').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let s = seal("a key");
        assert_eq!(open(&s).as_deref(), Some("a key"));
        assert_eq!(is_sealed(&s), cfg!(windows));
        assert_eq!(open("plain").as_deref(), Some("plain"));
        assert_eq!(open("dpapi:zz"), None);
        assert_ne!(random(16), random(16));
    }
}
