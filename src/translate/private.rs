//! Translate's two private settings, protected for the current Windows user.
use std::{
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    path::PathBuf,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB},
};

const LIMIT: usize = 64 * 1024;

fn path(id: &str) -> Option<PathBuf> {
    matches!(id, "deepl_api_key" | "kagi_session").then(|| crate::settings::dir().join(format!("translate-{id}.dpapi")))
}

// Bind each file to its provider too, so swapping the files can't send a key to the other one.
fn crypt(id: &str, data: &[u8], protect: bool) -> Option<Vec<u8>> {
    let blob = |b: &[u8]| CRYPT_INTEGER_BLOB { cbData: b.len() as u32, pbData: b.as_ptr().cast_mut() };
    let name = format!("cutecord/translate/{id}");
    let (input, entropy) = (blob(data), blob(name.as_bytes()));
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        let ok = if protect {
            CryptProtectData(&input, null(), &entropy, null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        } else {
            CryptUnprotectData(&input, null_mut(), &entropy, null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        };
        if ok == 0 || out.pbData.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize);
        let copy = bytes.to_vec();
        if !protect {
            for b in bytes {
                std::ptr::write_volatile(b, 0);
            }
        }
        LocalFree(out.pbData.cast());
        Some(copy)
    }
}

pub fn load(id: &str) -> String {
    let read = || {
        let file = File::open(path(id)?).ok()?;
        let mut bytes = vec![];
        file.take(LIMIT as u64 + 1).read_to_end(&mut bytes).ok()?;
        if bytes.is_empty() || bytes.len() > LIMIT {
            return None;
        }
        String::from_utf8(crypt(id, &bytes, false)?).ok()
    };
    read().unwrap_or_default()
}

pub fn store(id: &str, value: &str) -> bool {
    let Some(to) = path(id) else { return false };
    if value.trim().is_empty() {
        return match fs::remove_file(to) {
            Ok(()) => true,
            Err(e) => e.kind() == ErrorKind::NotFound,
        };
    }
    if value.len() > LIMIT / 2 {
        return false;
    }
    let Some(data) = crypt(id, value.as_bytes(), true) else { return false };
    if !to.parent().is_some_and(|dir| fs::create_dir_all(dir).is_ok()) {
        return false;
    }
    let tmp = to.with_extension(format!("{}.tmp", rand::random::<u64>()));
    let Ok(mut f) = File::create_new(&tmp) else { return false };
    let written = f.write_all(&data).and_then(|_| f.sync_all());
    drop(f);
    if written.and_then(|_| fs::rename(&tmp, to)).is_err() {
        let _ = fs::remove_file(tmp);
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protected_settings_are_bound_to_their_provider() {
        let sample = b"mercury venus earth";
        let sealed = crypt("deepl_api_key", sample, true).unwrap();
        assert_ne!(&sealed, sample);
        assert_eq!(crypt("deepl_api_key", &sealed, false).unwrap(), sample);
        assert!(crypt("kagi_session", &sealed, false).is_none());
        assert!(path("../settings").is_none());
    }
}
