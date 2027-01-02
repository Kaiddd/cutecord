//! Messages that Discord has on this PC. It shows them from there without asking its servers, so cutecord wouldn't know them, and
//! their menus and buttons would be missing. They're only read, with the SQLite that's part of Windows.
use crate::{app::App, state::Json};
use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::{
    ffi::{c_char, c_int, c_void, CString},
    path::{Path, PathBuf},
    ptr::null_mut,
    sync::{Arc, OnceLock},
};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

type Db = *mut c_void;
struct Sqlite {
    open: extern "system" fn(*const c_char, *mut Db, c_int, *const c_char) -> c_int,
    close: extern "system" fn(Db) -> c_int,
    wait: extern "system" fn(Db, c_int) -> c_int,
    prepare: extern "system" fn(Db, *const c_char, c_int, *mut Db, *mut *const c_char) -> c_int,
    step: extern "system" fn(Db) -> c_int,
    blob: extern "system" fn(Db, c_int) -> *const u8,
    size: extern "system" fn(Db, c_int) -> c_int,
    finalize: extern "system" fn(Db) -> c_int,
}
const READ_ONLY: c_int = 1;
const ROW: c_int = 100;
const DONE: c_int = 101;

#[allow(clippy::missing_transmute_annotations)]
fn sqlite() -> Option<&'static Sqlite> {
    static ALL: OnceLock<Option<Sqlite>> = OnceLock::new();
    ALL.get_or_init(|| unsafe {
        let name: Vec<u16> = "winsqlite3.dll\0".encode_utf16().collect();
        let m = LoadLibraryExW(name.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if m.is_null() {
            return None;
        }
        macro_rules! of {
            ($n:literal) => {
                std::mem::transmute(GetProcAddress(m, concat!($n, "\0").as_ptr())?)
            };
        }
        Some(Sqlite {
            open: of!("sqlite3_open_v2"),
            close: of!("sqlite3_close"),
            wait: of!("sqlite3_busy_timeout"),
            prepare: of!("sqlite3_prepare_v2"),
            step: of!("sqlite3_step"),
            blob: of!("sqlite3_column_blob"),
            size: of!("sqlite3_column_bytes"),
            finalize: of!("sqlite3_finalize"),
        })
    })
    .as_ref()
}

/// All of them, or only one.
fn read(file: &Path, one: Option<u64>) -> Result<Vec<Value>> {
    let l = sqlite().context("no SQLite")?;
    let path = CString::new(file.to_str().context("path")?)?;
    // A key is the channel, a colon and the message.
    let sql = CString::new(one.map_or("SELECT v FROM messages".into(), |id| format!("SELECT v FROM messages WHERE k LIKE '%:{id}'")))?;
    let (mut db, mut q, mut out) = (null_mut(), null_mut(), vec![]);
    let mut all = || {
        if (l.open)(path.as_ptr(), &mut db, READ_ONLY, std::ptr::null()) != 0 {
            bail!("can't be opened")
        }
        (l.wait)(db, 200);
        if (l.prepare)(db, sql.as_ptr(), -1, &mut q, null_mut()) != 0 {
            bail!("has no messages")
        }
        loop {
            match (l.step)(q) {
                ROW => {
                    let (b, n) = ((l.blob)(q, 0), (l.size)(q, 0));
                    if !b.is_null() && n > 0 {
                        // Only good until the next step.
                        let v = serde_json::from_slice::<Value>(unsafe { std::slice::from_raw_parts(b, n as usize) });
                        out.extend(v.ok().filter(|m| m.s("id").is_some() && m.s("channel_id").is_some() && m["author"].s("id").is_some()))
                    }
                }
                DONE => return Ok(()),
                e => bail!("can't be read: {e}"),
            }
        }
    };
    let r = all();
    (l.finalize)(q);
    (l.close)(db);
    r.map(|()| out)
}

fn file(app: &App) -> Option<PathBuf> {
    let me = app.st().me.clone();
    let f = app.root.read().unwrap_or_else(|e| e.into_inner()).join("phoenix").join("store").join(&me).join("cache.sqlite");
    (!me.is_empty() && f.is_file()).then_some(f)
}
/// After a login: everything Discord can show without asking.
pub fn load(app: &Arc<App>) {
    let app = app.clone();
    app.clone().rt.spawn_blocking(move || get(&app, None));
}
/// Gets those that aren't known yet.
pub fn get(app: &App, one: Option<u64>) {
    let Some(f) = file(app) else { return };
    match read(&f, one) {
        Ok(l) => {
            let mut st = app.st();
            l.into_iter().for_each(|m| st.note_stored(m));
            app.tell_translatable(&mut st)
        }
        Err(e) => eprintln!("Discord's stored messages: {e:#}"),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;
    /// A file like Discord's.
    pub fn write(to: &Path, l: &[Value]) {
        let s = sqlite().unwrap();
        let (path, mut db) = (CString::new(to.to_str().unwrap()).unwrap(), null_mut());
        assert_eq!((s.open)(path.as_ptr(), &mut db, 6, std::ptr::null()), 0);
        let run = |sql: String| {
            let (sql, mut q) = (CString::new(sql).unwrap(), null_mut());
            assert_eq!((s.prepare)(db, sql.as_ptr(), -1, &mut q, null_mut()), 0, "{sql:?}");
            (s.step)(q);
            (s.finalize)(q);
        };
        run("PRAGMA journal_mode=WAL".into());
        run("CREATE TABLE messages (k TEXT PRIMARY KEY NOT NULL, v BLOB NOT NULL)".into());
        for m in l {
            let hex: String = m.to_string().bytes().map(|b| format!("{b:02x}")).collect();
            run(format!("INSERT INTO messages VALUES ('{}:{}', x'{hex}')", m["channel_id"].as_str().unwrap_or("0"), m["id"].as_str().unwrap_or("0")))
        }
        (s.close)(db);
    }
    #[tokio::test]
    async fn what_discord_shows_from_its_own_storage_is_known() {
        let dir = std::env::temp_dir().join(format!("cutecord-stored-{}", std::process::id()));
        let at = dir.join("phoenix").join("store").join("1");
        std::fs::create_dir_all(&at).unwrap();
        let m = |id: &str, text: &str| json!({ "id": id, "channel_id": "3", "content": text, "author": { "id": "2", "username": "bob" }, "timestamp": "2026-12-01T00:00:00+00:00" });
        write(&at.join("cache.sqlite"), &[m("7", "a"), m("8", "stored"), json!({ "id": "9" })]);
        let app = App::new(crate::settings::Settings::busy()).unwrap();
        // Before a login nobody's are read.
        *app.root.write().unwrap() = dir.clone();
        get(&app, None);
        assert!(app.st().messages.is_empty());
        app.st().me = "1".into();
        app.st().cache_message(&m("8", "newer"));
        get(&app, Some(7));
        assert!(app.knows("7") && app.st().messages.len() == 2);
        get(&app, None);
        {
            let st = app.st();
            assert!(st.messages.len() == 2 && st.messages["8"].msg["content"] == "newer" && st.messages["7"].stored && !st.messages["8"].stored);
        }
        // What's stored may be what a plugin made of it: no edit, only because it's different.
        let s = app.s();
        let mut e = m("7", "b");
        (e["edited_timestamp"], e["mentions"]) = ("2026-12-01T00:01:00+00:00".into(), json!([]));
        crate::plugins::messages::incoming(&mut e, &s, &mut app.st());
        assert!(app.st().edits.is_empty() && !app.st().messages["7"].stored);
        e["content"] = "c".into();
        crate::plugins::messages::incoming(&mut e, &s, &mut app.st());
        assert_eq!(app.st().edits["7"][0].text, "b");
        let _ = std::fs::remove_dir_all(dir);
    }
}
