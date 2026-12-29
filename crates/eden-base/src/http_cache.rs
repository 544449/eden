//! GWToolbox's download cache (`Utils/HttpCache.cpp`
//! and `Resources::Download`, `5b450d994`): a response is kept on disk, one
//! body file per URL plus a small index; a fresh entry answers without a
//! request; a stale one is asked again with `If-None-Match` /
//! `If-Modified-Since`, and a `304` renews it. Only a 2xx body the caller
//! accepts (its `valid`) is kept, so an error page is never cached.
//!
//! | here | GWToolbox |
//! |---|---|
//! | [`HttpCache::find`] | `HttpCache::Find` |
//! | [`fresh_at`] | `IsFreshAt`: `now >= fetched && now - fetched < lifetime` |
//! | [`HttpCache::store`] | `HttpCache::Store` (the `ETag` / `Last-Modified` of the response; then `DropExpired`) |
//! | [`HttpCache::renew`] | `HttpCache::Renew` |
//! | [`drop_expired`] | `DropExpired`: older than [`MAX_ENTRY_AGE`], or expired without a validator |
//! | [`get`] | `Resources::Download(url, response, statusCode, cache_duration, valid)` |
//!
//! The lifetimes are GWToolbox's: [`PRICES`] (the trader quotes), [`WIKI`]
//! (Target Info's wiki lookups). GWToolbox's update check (10 min) and its
//! wiki-link redirect (1 h) have no Eden counterpart.
//!
//! **OURS:** the folder is `cache` in the profile root
//! (`crate::profile::data_file`; no profile: no cache, every call
//! goes to the network); the index is a tab-separated
//! text file (`http-index.tsv`, GWToolbox's is JSON); the key is the URL's
//! SHA-1 in hex (GWToolbox's SHA-256); a validator holding a tab or a line
//! break is not kept. A cache hit is answered as a `200` with no headers.
//! The files are read and written on the fetch's task, as GWToolbox's
//! worker thread does; one lock serialises them in this process.
//!
//! **Untrusted input:** the index and the bodies are Eden's own files, but
//! another program may have changed them: the index is read up to
//! [`MAX_INDEX_BYTES`] and a body up to [`MAX_BODY_BYTES`] (over: a miss);
//! a malformed index line is skipped.
//!
//! Source: GWToolbox++ `Utils/HttpCache.{h,cpp}`
//! and `Modules/Resources.cpp` (`5b450d994`, MIT).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use eden_web::{Gate, Response, WebClient};

/// `PriceCheckerModule`'s trader quotes: 5 minutes.
pub const PRICES: Duration = Duration::from_mins(5);
/// `TargetInfoWindow`'s wiki lookups: 1 hour.
pub const WIKI: Duration = Duration::from_hours(1);
/// `max_entry_age`: an entry older than this goes, validator or not (7 days).
pub const MAX_ENTRY_AGE: i64 = 7 * 24 * 60 * 60;
/// The largest index read (**OURS**).
pub const MAX_INDEX_BYTES: u64 = 1024 * 1024;
/// The largest body read back (**OURS**: above every caller's own cap).
pub const MAX_BODY_BYTES: u64 = 16 * 1024 * 1024;
/// The index's file name in the folder.
const INDEX_FILE: &str = "http-index.tsv";
/// The folder's name in the profile root.
const CACHE_DIR: &str = "cache";
/// `304 Not Modified`.
const NOT_MODIFIED: u16 = 304;

/// `cache_mutex`: one reader or writer of the folder at a time.
static LOCK: Mutex<()> = Mutex::new(());

/// A kept response (`HttpCache::Entry`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The body.
    pub body: Vec<u8>,
    /// Its `ETag` (empty: none).
    pub etag: String,
    /// Its `Last-Modified` (empty: none).
    pub last_modified: String,
    /// When it was fetched or renewed, Unix seconds.
    pub fetched: i64,
}

/// One index row (`IndexEntry`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Indexed {
    fetched: i64,
    lifetime: i64,
    etag: String,
    last_modified: String,
}

/// Key → row.
type Index = BTreeMap<String, Indexed>;

/// The cache in one folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpCache {
    folder: PathBuf,
}

/// Now, Unix seconds (`NowSeconds`).
pub fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// `IsFreshAt`.
pub const fn fresh_at(fetched: i64, lifetime: i64, now: i64) -> bool {
    now >= fetched && now.saturating_sub(fetched) < lifetime
}

/// `lifetime` in whole seconds.
fn secs(lifetime: Duration) -> i64 {
    i64::try_from(lifetime.as_secs()).unwrap_or(i64::MAX)
}

/// `KeyOf`: the URL's digest in hex.
fn key_of(url: &str) -> String {
    let mut key = String::with_capacity(40);
    for byte in eden_web::codec::sha1(url.as_bytes()) {
        let _ = write!(key, "{byte:02x}");
    }
    key
}

/// A validator as kept: one line, no tab (else none).
fn validator(value: Option<&str>) -> String {
    value
        .map(str::trim)
        .filter(|v| !v.contains(['\t', '\r', '\n']))
        .unwrap_or_default()
        .to_owned()
}

/// `path`'s bytes, at most `max` (more: `None`).
fn read_bounded(path: &Path, max: u64) -> Option<Vec<u8>> {
    let file = std::fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(max.saturating_add(1))
        .read_to_end(&mut bytes)
        .ok()?;
    (u64::try_from(bytes.len()).unwrap_or(u64::MAX) <= max).then_some(bytes)
}

/// `DropExpired`: rows older than [`MAX_ENTRY_AGE`], or past their lifetime
/// with no validator to ask again with, leave the index and their bodies.
fn drop_expired(folder: &Path, index: &mut Index, now: i64) {
    index.retain(|key, row| {
        let validated = !row.etag.is_empty() || !row.last_modified.is_empty();
        let expired = !fresh_at(row.fetched, row.lifetime, now);
        let too_old = now.saturating_sub(row.fetched) > MAX_ENTRY_AGE;
        let keep = !(too_old || (expired && !validated));
        if !keep {
            let _ = std::fs::remove_file(folder.join(format!("{key}.body")));
        }
        keep
    });
}

impl HttpCache {
    /// The cache in `folder` (made on the first store).
    pub const fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    /// The process's cache: `cache` in the profile root; `None` without a
    /// profile (nothing is kept).
    pub fn process() -> Option<Self> {
        crate::profile::data_file(CACHE_DIR).map(Self::new)
    }

    fn body_path(&self, key: &str) -> PathBuf {
        self.folder.join(format!("{key}.body"))
    }

    /// `LoadIndex`: the rows read (none for a missing or unreadable file).
    fn load_index(&self) -> Index {
        let Some(bytes) = read_bounded(&self.folder.join(INDEX_FILE), MAX_INDEX_BYTES) else {
            return Index::new();
        };
        let text = String::from_utf8_lossy(&bytes);
        let mut index = Index::new();
        for line in text.lines() {
            let mut f = line.split('\t');
            let (Some(key), Some(fetched), Some(lifetime), Some(etag), Some(modified), None) =
                (f.next(), f.next(), f.next(), f.next(), f.next(), f.next())
            else {
                continue;
            };
            let (Ok(fetched), Ok(lifetime)) = (fetched.parse(), lifetime.parse()) else {
                continue;
            };
            if key.len() != 40 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
                continue;
            }
            index.insert(
                key.to_owned(),
                Indexed {
                    fetched,
                    lifetime,
                    etag: etag.to_owned(),
                    last_modified: modified.to_owned(),
                },
            );
        }
        index
    }

    /// `SaveIndex`.
    fn save_index(&self, index: &Index) {
        let mut text = String::new();
        for (key, row) in index {
            let _ = writeln!(
                text,
                "{key}\t{}\t{}\t{}\t{}",
                row.fetched, row.lifetime, row.etag, row.last_modified
            );
        }
        if let Err(error) = std::fs::write(self.folder.join(INDEX_FILE), text) {
            tracing::debug!(%error, "http cache: index not written");
        }
    }

    /// `Find`: the kept response of `url`, fresh or not.
    pub fn find(&self, url: &str) -> Option<Entry> {
        let key = key_of(url);
        let _lock = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let index = self.load_index();
        let row = index.get(&key)?;
        let body = read_bounded(&self.body_path(&key), MAX_BODY_BYTES)?;
        Some(Entry {
            body,
            etag: row.etag.clone(),
            last_modified: row.last_modified.clone(),
            fetched: row.fetched,
        })
    }

    /// `Store`: `response`'s body and validators kept for `url`, fetched
    /// `now`; the index swept ([`drop_expired`]).
    pub fn store(&self, url: &str, response: &Response, lifetime: Duration, now: i64) {
        let key = key_of(url);
        let _lock = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = std::fs::create_dir_all(&self.folder);
        if let Err(error) = std::fs::write(self.body_path(&key), &response.body) {
            tracing::debug!(%error, "http cache: body not written");
            return;
        }
        let mut index = self.load_index();
        index.insert(
            key,
            Indexed {
                fetched: now,
                lifetime: secs(lifetime),
                etag: validator(response.header("etag")),
                last_modified: validator(response.header("last-modified")),
            },
        );
        drop_expired(&self.folder, &mut index, now);
        self.save_index(&index);
    }

    /// `Renew`: `url`'s row fetched `now`, for `lifetime`.
    pub fn renew(&self, url: &str, lifetime: Duration, now: i64) {
        let key = key_of(url);
        let _lock = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let mut index = self.load_index();
        let Some(row) = index.get_mut(&key) else {
            return;
        };
        row.fetched = now;
        row.lifetime = secs(lifetime);
        self.save_index(&index);
    }
}

/// `entry`'s conditional request fields (`SetHeader("If-None-Match")`,
/// `"If-Modified-Since"`), those it has.
pub fn conditional(entry: &Entry) -> Vec<(&'static str, String)> {
    let mut fields = Vec::new();
    if !entry.etag.is_empty() {
        fields.push(("If-None-Match", entry.etag.clone()));
    }
    if !entry.last_modified.is_empty() {
        fields.push(("If-Modified-Since", entry.last_modified.clone()));
    }
    fields
}

/// A kept body answered as a `200` (`response = stored->body; return true`).
fn answered(body: Vec<u8>, headers: Vec<(String, String)>) -> Response {
    Response {
        status: 200,
        headers,
        body,
    }
}

/// What a fetch's `response` leaves: a `304` with a kept `stored` renews it
/// and answers its body; a 2xx body that `valid` accepts is kept; anything
/// else passes through untouched.
pub fn settle(
    cache: Option<&HttpCache>,
    url: &str,
    lifetime: Duration,
    stored: Option<Entry>,
    response: Response,
    valid: &dyn Fn(&[u8]) -> bool,
) -> Response {
    if let (Some(cache), Some(entry)) = (cache, stored)
        && response.status == NOT_MODIFIED
    {
        cache.renew(url, lifetime, now_secs());
        return answered(entry.body, response.headers);
    }
    if let Some(cache) = cache
        && response.is_success()
        && valid(&response.body)
    {
        cache.store(url, &response, lifetime, now_secs());
    }
    response
}

/// `Resources::Download` with a cache: `GET url` through `client`, answered
/// from `cache` while its entry is fresh for `lifetime`, else asked
/// conditionally ([`conditional`], [`settle`]). The gate is checked first:
/// closed, nothing is read, kept or sent.
///
/// # Errors
///
/// `eden_web`'s ([`WebClient::get`]).
pub async fn get(
    client: &WebClient,
    gate: Gate,
    cache: Option<&HttpCache>,
    url: &str,
    lifetime: Duration,
    valid: &(dyn Fn(&[u8]) -> bool + Sync),
) -> eden_web::Result<Response> {
    if !gate.is_open() {
        return Err(eden_web::Error::Off);
    }
    let stored = cache.and_then(|c| c.find(url));
    if let Some(entry) = &stored
        && fresh_at(entry.fetched, secs(lifetime), now_secs())
    {
        return Ok(answered(entry.body.clone(), Vec::new()));
    }
    let extra = stored.as_ref().map_or_default(conditional);
    let fields: Vec<(&str, &str)> = extra.iter().map(|(n, v)| (*n, v.as_str())).collect();
    let response = client.get(gate, url, &fields).await?;
    Ok(settle(cache, url, lifetime, stored, response, valid))
}

#[cfg(test)]
mod tests;
