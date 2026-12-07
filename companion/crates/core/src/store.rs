//! SQLite storage for feeds, episodes and settings.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::model::*;

pub struct Store {
    conn: Mutex<Connection>,
}

/// The original tables. Later changes are in [`MIGRATIONS`].
const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS feeds (
    id             INTEGER PRIMARY KEY,
    url            TEXT NOT NULL UNIQUE,
    title          TEXT NOT NULL,
    description    TEXT NOT NULL DEFAULT '',
    site_url       TEXT,
    image_url      TEXT,
    image_path     TEXT,
    kind           TEXT NOT NULL,
    added_at       INTEGER NOT NULL,
    last_refreshed INTEGER,
    etag           TEXT,
    last_modified  TEXT,
    last_error     TEXT
);
CREATE TABLE IF NOT EXISTS episodes (
    id            INTEGER PRIMARY KEY,
    feed_id       INTEGER REFERENCES feeds(id) ON DELETE CASCADE,
    show          TEXT NOT NULL DEFAULT '',
    guid          TEXT NOT NULL,
    title         TEXT NOT NULL,
    description   TEXT NOT NULL DEFAULT '',
    published_at  INTEGER,
    duration_secs INTEGER,
    media_url     TEXT,
    media_type    TEXT,
    page_url      TEXT,
    size_bytes    INTEGER,
    state         TEXT NOT NULL DEFAULT 'available',
    local_path    TEXT,
    error         TEXT,
    downloaded_at INTEGER,
    device_path   TEXT,
    is_new        INTEGER NOT NULL DEFAULT 0,
    created_at    INTEGER NOT NULL,
    UNIQUE (feed_id, guid)
);
CREATE INDEX IF NOT EXISTS episodes_feed ON episodes (feed_id, published_at DESC);
CREATE INDEX IF NOT EXISTS episodes_state ON episodes (state);
CREATE TABLE IF NOT EXISTS settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
"#;

/// Changes made after the first release, applied in order. The database
/// remembers how many it has had (`PRAGMA user_version`). Only ever append.
const MIGRATIONS: &[&str] = &[
    // 1: tracks, thumbnails, and remembering what should change on the phone.
    "ALTER TABLE episodes ADD COLUMN artist TEXT;
     ALTER TABLE episodes ADD COLUMN image_url TEXT;
     ALTER TABLE episodes ADD COLUMN image_path TEXT;
     ALTER TABLE episodes ADD COLUMN position INTEGER;
     ALTER TABLE episodes ADD COLUMN device_stale_path TEXT;
     ALTER TABLE episodes ADD COLUMN remove_pending INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE episodes ADD COLUMN sent_at INTEGER;",
    // 2: playlists and playlist track memberships.
    "CREATE TABLE IF NOT EXISTS playlists (
         id         INTEGER PRIMARY KEY,
         name       TEXT NOT NULL UNIQUE COLLATE NOCASE,
         created_at INTEGER NOT NULL,
         updated_at INTEGER NOT NULL
     );
     CREATE TABLE IF NOT EXISTS playlist_items (
         playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
         episode_id  INTEGER NOT NULL REFERENCES episodes(id) ON DELETE CASCADE,
         position    INTEGER NOT NULL,
         added_at    INTEGER NOT NULL,
         PRIMARY KEY (playlist_id, episode_id)
     );
     CREATE INDEX IF NOT EXISTS playlist_items_order ON playlist_items (playlist_id, position);",
    // 3: playback progress and listened state mirrored from Kompakt Music.
    "ALTER TABLE episodes ADD COLUMN listened INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE episodes ADD COLUMN playback_pos_secs INTEGER NOT NULL DEFAULT 0;",
];

const EPISODE_COLUMNS: &str = "e.id, e.feed_id, COALESCE(f.title, e.show), e.guid, e.title, \
     e.description, e.published_at, e.duration_secs, e.media_url, e.media_type, e.page_url, \
     e.size_bytes, e.state, e.local_path, e.error, e.device_path, e.is_new, e.artist, f.kind, \
     e.image_path, e.remove_pending, e.device_stale_path, e.downloaded_at, \
     e.listened, e.playback_pos_secs";

const EPISODE_FROM: &str = "FROM episodes e LEFT JOIN feeds f ON f.id = e.feed_id";

fn episode_from_row(row: &Row<'_>) -> rusqlite::Result<Episode> {
    Ok(Episode {
        id: row.get(0)?,
        feed_id: row.get(1)?,
        show: row.get(2)?,
        guid: row.get(3)?,
        title: row.get(4)?,
        description: row.get(5)?,
        published_at: row.get(6)?,
        duration_secs: row.get(7)?,
        media_url: row.get(8)?,
        media_type: row.get(9)?,
        page_url: row.get(10)?,
        size_bytes: row.get::<_, Option<i64>>(11)?.map(|n| n.max(0) as u64),
        state: EpisodeState::parse(&row.get::<_, String>(12)?),
        local_path: row.get::<_, Option<String>>(13)?.map(PathBuf::from),
        error: row.get(14)?,
        device_path: row.get(15)?,
        is_new: row.get::<_, i64>(16)? != 0,
        artist: row.get(17)?,
        feed_kind: row
            .get::<_, Option<String>>(18)?
            .map(|kind| FeedKind::parse(&kind)),
        image_path: row.get::<_, Option<String>>(19)?.map(PathBuf::from),
        remove_pending: row.get::<_, i64>(20)? != 0,
        stale_device_path: row.get(21)?,
        downloaded_at: row.get(22)?,
        listened: row.get::<_, i64>(23)? != 0,
        playback_pos_secs: row.get::<_, i64>(24)?.max(0) as u32,
    })
}

fn feed_from_row(row: &Row<'_>) -> rusqlite::Result<Feed> {
    Ok(Feed {
        id: row.get(0)?,
        url: row.get(1)?,
        title: row.get(2)?,
        description: row.get(3)?,
        site_url: row.get(4)?,
        image_url: row.get(5)?,
        image_path: row.get::<_, Option<String>>(6)?.map(PathBuf::from),
        kind: FeedKind::parse(&row.get::<_, String>(7)?),
        last_refreshed: row.get(8)?,
        last_error: row.get(9)?,
        episode_count: row.get(10)?,
        new_count: row.get(11)?,
        downloaded_count: row.get(12)?,
    })
}

/// `downloaded_count` counts what the user has taken from this feed: on the
/// phone, or on this computer on its way there.
const FEED_SELECT: &str = "SELECT f.id, f.url, f.title, f.description, f.site_url, f.image_url, \
     f.image_path, f.kind, f.last_refreshed, f.last_error, \
     (SELECT COUNT(*) FROM episodes e WHERE e.feed_id = f.id), \
     (SELECT COUNT(*) FROM episodes e WHERE e.feed_id = f.id AND e.is_new = 1), \
     (SELECT COUNT(*) FROM episodes e WHERE e.feed_id = f.id \
        AND (e.state = 'downloaded' OR e.device_path IS NOT NULL)) \
     FROM feeds f";

/// What a refresh learned about a feed. `None` leaves the stored value alone.
#[derive(Debug, Clone, Default)]
pub struct FeedMeta {
    pub title: Option<String>,
    pub description: Option<String>,
    pub site_url: Option<String>,
    pub image_url: Option<String>,
    pub kind: Option<FeedKind>,
}

pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)
            .with_context(|| format!("could not open the database at {}", path.display()))?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(mut conn: Connection) -> Result<Self> {
        conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL;")?;
        conn.execute_batch(SCHEMA)?;
        Self::migrate(&mut conn)?;
        Ok(Store {
            conn: Mutex::new(conn),
        })
    }

    fn migrate(conn: &mut Connection) -> Result<()> {
        let done: usize =
            conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? as usize;
        for (index, sql) in MIGRATIONS.iter().enumerate().skip(done) {
            let tx = conn.transaction()?;
            tx.execute_batch(sql)
                .with_context(|| format!("database migration {} failed", index + 1))?;
            tx.execute_batch(&format!("PRAGMA user_version = {}", index + 1))?;
            tx.commit()?;
        }
        Ok(())
    }

    fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    // ---- settings -------------------------------------------------------

    pub fn load_settings(&self) -> Result<Option<Settings>> {
        let json: Option<String> = self
            .conn()
            .query_row(
                "SELECT value FROM settings WHERE key = 'settings'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        Ok(match json {
            Some(json) => serde_json::from_str(&json).ok(),
            None => None,
        })
    }

    pub fn save_settings(&self, settings: &Settings) -> Result<()> {
        self.conn().execute(
            "INSERT INTO settings (key, value) VALUES ('settings', ?1) \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![serde_json::to_string(settings)?],
        )?;
        Ok(())
    }

    /// A small remembered fact that is not a setting, e.g. the phone's
    /// Wi-Fi address.
    pub fn note(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn set_note(&self, key: &str, value: &str) -> Result<()> {
        self.conn().execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    // ---- feeds ----------------------------------------------------------

    pub fn feeds(&self) -> Result<Vec<Feed>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(&format!("{FEED_SELECT} ORDER BY f.title COLLATE NOCASE"))?;
        let rows = stmt.query_map([], feed_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn feed(&self, id: FeedId) -> Result<Option<Feed>> {
        Ok(self
            .conn()
            .query_row(
                &format!("{FEED_SELECT} WHERE f.id = ?1"),
                params![id],
                feed_from_row,
            )
            .optional()?)
    }

    pub fn feed_id_by_url(&self, url: &str) -> Result<Option<FeedId>> {
        Ok(self
            .conn()
            .query_row("SELECT id FROM feeds WHERE url = ?1", params![url], |r| {
                r.get(0)
            })
            .optional()?)
    }

    pub fn insert_feed(&self, url: &str, meta: &FeedMeta) -> Result<FeedId> {
        let conn = self.conn();
        conn.execute(
            "INSERT INTO feeds (url, title, description, site_url, image_url, kind, added_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                url,
                meta.title.as_deref().unwrap_or(url),
                meta.description.as_deref().unwrap_or(""),
                meta.site_url,
                meta.image_url,
                meta.kind.unwrap_or(FeedKind::Other).as_str(),
                now()
            ],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn update_feed_meta(&self, id: FeedId, meta: &FeedMeta) -> Result<()> {
        self.conn().execute(
            "UPDATE feeds SET title = COALESCE(?2, title), description = COALESCE(?3, description), \
             site_url = COALESCE(?4, site_url), image_url = COALESCE(?5, image_url), \
             kind = COALESCE(?6, kind) WHERE id = ?1",
            params![
                id,
                meta.title,
                meta.description,
                meta.site_url,
                meta.image_url,
                meta.kind.map(FeedKind::as_str)
            ],
        )?;
        Ok(())
    }

    /// Record the outcome of a refresh. Cache validators are only replaced
    /// when the refresh succeeded.
    pub fn set_feed_refreshed(
        &self,
        id: FeedId,
        validators: Option<(Option<&str>, Option<&str>)>,
        error: Option<&str>,
    ) -> Result<()> {
        let conn = self.conn();
        conn.execute(
            "UPDATE feeds SET last_refreshed = ?2, last_error = ?3 WHERE id = ?1",
            params![id, now(), error],
        )?;
        if let Some((etag, last_modified)) = validators {
            conn.execute(
                "UPDATE feeds SET etag = ?2, last_modified = ?3 WHERE id = ?1",
                params![id, etag, last_modified],
            )?;
        }
        Ok(())
    }

    pub fn feed_validators(&self, id: FeedId) -> Result<(Option<String>, Option<String>)> {
        Ok(self
            .conn()
            .query_row(
                "SELECT etag, last_modified FROM feeds WHERE id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .unwrap_or((None, None)))
    }

    pub fn set_feed_image(&self, id: FeedId, path: &Path) -> Result<()> {
        self.conn().execute(
            "UPDATE feeds SET image_path = ?2 WHERE id = ?1",
            params![id, path.to_string_lossy()],
        )?;
        Ok(())
    }

    /// Unsubscribe. Episodes that are on this computer or on the phone are
    /// kept (detached from the feed); the rest go away with it. Returns the
    /// thumbnail files of the episodes that were deleted.
    pub fn remove_feed(&self, id: FeedId) -> Result<Vec<PathBuf>> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE episodes SET show = (SELECT title FROM feeds WHERE id = ?1), feed_id = NULL, \
             is_new = 0 \
             WHERE feed_id = ?1 AND (state != 'available' OR device_path IS NOT NULL)",
            params![id],
        )?;
        let images = {
            let mut stmt = tx.prepare(
                "SELECT image_path FROM episodes WHERE feed_id = ?1 AND image_path IS NOT NULL",
            )?;
            let rows = stmt.query_map(params![id], |r| r.get::<_, String>(0))?;
            rows.filter_map(|path| path.ok())
                .map(PathBuf::from)
                .collect()
        };
        tx.execute("DELETE FROM feeds WHERE id = ?1", params![id])?;
        tx.commit()?;
        Ok(images)
    }

    // ---- episodes -------------------------------------------------------

    /// Insert episodes that are not known yet and refresh the details of
    /// those that are. Returns how many were new.
    pub fn upsert_episodes(
        &self,
        feed_id: FeedId,
        episodes: &[NewEpisode],
        mark_new: bool,
    ) -> Result<usize> {
        self.write_episodes(feed_id, episodes, mark_new, true)
    }

    /// Insert the episodes that are not known yet, marked as new, and leave
    /// the others exactly as they are. Returns how many were new.
    pub fn add_new_episodes(&self, feed_id: FeedId, episodes: &[NewEpisode]) -> Result<usize> {
        self.write_episodes(feed_id, episodes, true, false)
    }

    /// Insert the episodes that are not known yet and leave the others
    /// exactly as they are. Returns how many were new.
    pub fn insert_missing_episodes(
        &self,
        feed_id: FeedId,
        episodes: &[NewEpisode],
    ) -> Result<usize> {
        self.write_episodes(feed_id, episodes, false, false)
    }

    fn write_episodes(
        &self,
        feed_id: FeedId,
        episodes: &[NewEpisode],
        mark_new: bool,
        update_existing: bool,
    ) -> Result<usize> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let mut inserted = 0;
        {
            let mut insert = tx.prepare(
                "INSERT INTO episodes (feed_id, guid, title, description, published_at, \
                 duration_secs, media_url, media_type, page_url, size_bytes, is_new, created_at, \
                 artist, image_url, position) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15) \
                 ON CONFLICT(feed_id, guid) DO NOTHING",
            )?;
            // Where an episode sits in the list follows the source even once
            // it has been downloaded; its other details are then frozen.
            let mut reposition = tx.prepare(
                "UPDATE episodes SET position = ?3, image_url = COALESCE(image_url, ?4) \
                 WHERE feed_id = ?1 AND guid = ?2",
            )?;
            let mut update = tx.prepare(
                "UPDATE episodes SET title = ?3, description = ?4, \
                 published_at = COALESCE(?5, published_at), \
                 duration_secs = COALESCE(?6, duration_secs), media_url = ?7, media_type = ?8, \
                 page_url = ?9, size_bytes = COALESCE(?10, size_bytes), \
                 artist = COALESCE(?11, artist) \
                 WHERE feed_id = ?1 AND guid = ?2 AND state = 'available' AND device_path IS NULL",
            )?;
            let created = now();
            for ep in episodes {
                let size = ep.size_bytes.map(|n| n as i64);
                let changed = insert.execute(params![
                    feed_id,
                    ep.guid,
                    ep.title,
                    ep.description,
                    ep.published_at,
                    ep.duration_secs,
                    ep.media_url,
                    ep.media_type,
                    ep.page_url,
                    size,
                    mark_new as i64,
                    created,
                    ep.artist,
                    ep.image_url,
                    ep.position
                ])?;
                if changed > 0 {
                    inserted += 1;
                } else if update_existing {
                    reposition.execute(params![feed_id, ep.guid, ep.position, ep.image_url])?;
                    update.execute(params![
                        feed_id,
                        ep.guid,
                        ep.title,
                        ep.description,
                        ep.published_at,
                        ep.duration_secs,
                        ep.media_url,
                        ep.media_type,
                        ep.page_url,
                        size,
                        ep.artist
                    ])?;
                }
            }
        }
        tx.commit()?;
        Ok(inserted)
    }

    /// Forget listed episodes the user has not taken (YouTube Shorts that an
    /// earlier version listed, say). Returns their thumbnail files.
    pub fn delete_untaken(&self, feed_id: FeedId, guids: &[String]) -> Result<Vec<PathBuf>> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let mut images = Vec::new();
        {
            let mut find = tx.prepare(
                "SELECT id, image_path FROM episodes WHERE feed_id = ?1 AND guid = ?2 \
                 AND state = 'available' AND device_path IS NULL",
            )?;
            let mut delete = tx.prepare("DELETE FROM episodes WHERE id = ?1")?;
            for guid in guids {
                let found: Option<(EpisodeId, Option<String>)> = find
                    .query_row(params![feed_id, guid], |r| Ok((r.get(0)?, r.get(1)?)))
                    .optional()?;
                if let Some((id, image)) = found {
                    delete.execute(params![id])?;
                    images.extend(image.map(PathBuf::from));
                }
            }
        }
        tx.commit()?;
        Ok(images)
    }

    /// Fill in lengths learned from elsewhere, without overwriting any.
    pub fn fill_durations(&self, feed_id: FeedId, durations: &[(String, u32)]) -> Result<usize> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let mut changed = 0;
        {
            let mut stmt = tx.prepare(
                "UPDATE episodes SET duration_secs = ?3 \
                 WHERE feed_id = ?1 AND guid = ?2 AND duration_secs IS NULL",
            )?;
            for (guid, secs) in durations {
                changed += stmt.execute(params![feed_id, guid, secs])?;
            }
        }
        tx.commit()?;
        Ok(changed)
    }

    /// Add a one-off download. Returns the existing row if this link was
    /// added before.
    pub fn insert_single(&self, url: &str, direct: bool) -> Result<EpisodeId> {
        let conn = self.conn();
        let existing: Option<EpisodeId> = conn
            .query_row(
                "SELECT id FROM episodes WHERE feed_id IS NULL AND guid = ?1",
                params![url],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = existing {
            return Ok(id);
        }
        let (media_url, page_url) = if direct {
            (Some(url), None)
        } else {
            (None, Some(url))
        };
        conn.execute(
            "INSERT INTO episodes (feed_id, guid, title, media_url, page_url, published_at, created_at) \
             VALUES (NULL, ?1, ?2, ?3, ?4, ?5, ?5)",
            params![url, url, media_url, page_url, now()],
        )?;
        Ok(conn.last_insert_rowid())
    }

    fn query_episodes(&self, tail: &str, args: impl rusqlite::Params) -> Result<Vec<Episode>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(&format!("SELECT {EPISODE_COLUMNS} {EPISODE_FROM} {tail}"))?;
        let rows = stmt.query_map(args, episode_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn episode(&self, id: EpisodeId) -> Result<Option<Episode>> {
        Ok(self
            .query_episodes("WHERE e.id = ?1", params![id])?
            .into_iter()
            .next())
    }

    /// A feed's episodes: playlists in their own order, shows newest first.
    pub fn episodes_for_feed(&self, feed_id: FeedId) -> Result<Vec<Episode>> {
        self.query_episodes(
            "WHERE e.feed_id = ?1 \
             ORDER BY e.position IS NULL, e.position ASC, e.published_at DESC, e.id ASC",
            params![feed_id],
        )
    }

    /// Newest episodes across all shows (playlists have no "newest").
    pub fn latest(&self, limit: u32) -> Result<Vec<Episode>> {
        self.query_episodes(
            "WHERE e.feed_id IS NOT NULL AND f.kind NOT IN ('playlist', 'spotify') \
             AND e.published_at IS NOT NULL \
             ORDER BY e.published_at DESC, e.id DESC LIMIT ?1",
            params![limit],
        )
    }

    /// Everything the user has taken: on the phone, on its way there, or
    /// being downloaded. Work in progress first, then newest first.
    pub fn taken(&self) -> Result<Vec<Episode>> {
        self.query_episodes(
            "WHERE e.state != 'available' OR e.device_path IS NOT NULL OR e.feed_id IS NULL \
             ORDER BY (e.device_path IS NOT NULL AND e.state = 'available'), \
             COALESCE(e.sent_at, e.downloaded_at, e.created_at) DESC, e.id DESC",
            [],
        )
    }

    /// Downloaded episodes that have not reached the phone.
    pub fn pending_for_device(&self) -> Result<Vec<Episode>> {
        self.query_episodes(
            "WHERE e.state = 'downloaded' AND e.device_path IS NULL \
             ORDER BY e.downloaded_at ASC, e.id ASC",
            [],
        )
    }

    /// Episodes the user asked to have taken off the phone.
    pub fn pending_removals(&self) -> Result<Vec<Episode>> {
        self.query_episodes(
            "WHERE e.remove_pending = 1 AND e.device_path IS NOT NULL ORDER BY e.id",
            [],
        )
    }

    /// Episodes with a file on this computer or (as far as we know) the phone.
    pub fn with_local_or_device(&self) -> Result<Vec<Episode>> {
        self.query_episodes(
            "WHERE e.state = 'downloaded' OR e.device_path IS NOT NULL ORDER BY e.id",
            [],
        )
    }

    /// Downloads that failed.
    pub fn failed(&self) -> Result<Vec<Episode>> {
        self.query_episodes("WHERE e.state = 'failed' ORDER BY e.id", [])
    }

    /// Record an audio file found on the phone that does not match any
    /// subscribed episode. Returns the existing row if this path is already known.
    pub fn insert_device_file(
        &self,
        path: &str,
        show: &str,
        title: &str,
        size_bytes: u64,
        modified_at: Option<i64>,
    ) -> Result<EpisodeId> {
        let guid = format!("device:{path}");
        let stamp = modified_at.unwrap_or_else(now);
        let conn = self.conn();
        let existing: Option<EpisodeId> = conn
            .query_row(
                "SELECT id FROM episodes WHERE device_path = ?1 OR (feed_id IS NULL AND guid = ?2)",
                params![path, guid],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = existing {
            conn.execute(
                "UPDATE episodes SET device_path = ?2, size_bytes = ?3, \
                 sent_at = COALESCE(sent_at, ?4), remove_pending = 0 WHERE id = ?1",
                params![id, path, size_bytes as i64, stamp],
            )?;
            return Ok(id);
        }
        conn.execute(
            "INSERT INTO episodes (feed_id, show, guid, title, size_bytes, state, \
             device_path, sent_at, created_at) \
             VALUES (NULL, ?1, ?2, ?3, ?4, 'available', ?5, ?6, ?6)",
            params![show, guid, title, size_bytes as i64, path, stamp],
        )?;
        Ok(conn.last_insert_rowid())
    }

    /// Episodes that have a thumbnail address but no thumbnail yet.
    pub fn missing_thumbnails(
        &self,
        feed_id: FeedId,
        limit: u32,
    ) -> Result<Vec<(EpisodeId, String)>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, image_url FROM episodes \
             WHERE feed_id = ?1 AND image_url IS NOT NULL AND image_path IS NULL \
             ORDER BY position IS NULL, position ASC, published_at DESC, id ASC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![feed_id, limit], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn set_episode_image(&self, id: EpisodeId, path: &Path) -> Result<()> {
        self.conn().execute(
            "UPDATE episodes SET image_path = ?2 WHERE id = ?1",
            params![id, path.to_string_lossy()],
        )?;
        Ok(())
    }

    pub fn set_state(&self, id: EpisodeId, state: EpisodeState, error: Option<&str>) -> Result<()> {
        self.conn().execute(
            "UPDATE episodes SET state = ?2, error = ?3 WHERE id = ?1",
            params![id, state.as_str(), error],
        )?;
        Ok(())
    }

    /// Fill in details learned while downloading (yt-dlp reports the real
    /// title, uploader and duration). `None` leaves a value alone.
    pub fn set_details(
        &self,
        id: EpisodeId,
        title: Option<&str>,
        show: Option<&str>,
        duration_secs: Option<u32>,
        published_at: Option<i64>,
    ) -> Result<()> {
        self.conn().execute(
            "UPDATE episodes SET title = COALESCE(?2, title), show = COALESCE(?3, show), \
             duration_secs = COALESCE(?4, duration_secs), \
             published_at = COALESCE(?5, published_at) WHERE id = ?1",
            params![id, title, show, duration_secs, published_at],
        )?;
        Ok(())
    }

    pub fn set_artist(&self, id: EpisodeId, artist: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE episodes SET artist = ?2 WHERE id = ?1",
            params![id, artist],
        )?;
        Ok(())
    }

    pub fn set_downloaded(&self, id: EpisodeId, path: &Path, size: u64) -> Result<()> {
        self.conn().execute(
            "UPDATE episodes SET state = 'downloaded', local_path = ?2, size_bytes = ?3, \
             error = NULL, downloaded_at = ?4, is_new = 0 WHERE id = ?1",
            params![id, path.to_string_lossy(), size as i64, now()],
        )?;
        Ok(())
    }

    /// The local file was renamed (and perhaps retagged, changing its size).
    pub fn set_local_path(&self, id: EpisodeId, path: &Path, size: u64) -> Result<()> {
        self.conn().execute(
            "UPDATE episodes SET local_path = ?2, size_bytes = ?3 WHERE id = ?1",
            params![id, path.to_string_lossy(), size as i64],
        )?;
        Ok(())
    }

    /// Forget the local copy (the file itself is removed by the caller).
    pub fn clear_local(&self, id: EpisodeId) -> Result<()> {
        self.conn().execute(
            "UPDATE episodes SET state = 'available', local_path = NULL, error = NULL WHERE id = ?1",
            params![id],
        )?;
        Ok(())
    }

    /// Record where the file is on the phone (`None`: it is not there).
    /// Either way, any pending request to remove it is settled.
    pub fn set_device_path(&self, id: EpisodeId, device_path: Option<&str>) -> Result<()> {
        self.set_device_path_at(id, device_path, None)
    }

    /// Record where the file is on the phone, optionally supplying when it was
    /// put there (for files discovered on the phone).
    pub fn set_device_path_at(
        &self,
        id: EpisodeId,
        device_path: Option<&str>,
        sent_at: Option<i64>,
    ) -> Result<()> {
        let stamp = sent_at.unwrap_or_else(now);
        self.conn().execute(
            "UPDATE episodes SET device_path = ?2, remove_pending = 0, \
             sent_at = CASE WHEN ?2 IS NULL THEN NULL ELSE COALESCE(sent_at, ?3) END \
             WHERE id = ?1",
            params![id, device_path, stamp],
        )?;
        Ok(())
    }

    pub fn set_size_bytes(&self, id: EpisodeId, size: u64) -> Result<()> {
        self.conn().execute(
            "UPDATE episodes SET size_bytes = ?2 WHERE id = ?1 AND size_bytes IS NULL",
            params![id, size as i64],
        )?;
        Ok(())
    }

    /// The copy on the phone is out of date (renamed or retagged here).
    /// It is replaced at the next send, and the old file removed then.
    pub fn mark_device_stale(&self, id: EpisodeId) -> Result<()> {
        self.conn().execute(
            "UPDATE episodes SET device_stale_path = COALESCE(device_stale_path, device_path), \
             device_path = NULL WHERE id = ?1 AND device_path IS NOT NULL",
            params![id],
        )?;
        Ok(())
    }

    pub fn clear_device_stale(&self, id: EpisodeId) -> Result<()> {
        self.conn().execute(
            "UPDATE episodes SET device_stale_path = NULL WHERE id = ?1",
            params![id],
        )?;
        Ok(())
    }

    pub fn set_remove_pending(&self, id: EpisodeId, pending: bool) -> Result<()> {
        self.conn().execute(
            "UPDATE episodes SET remove_pending = ?2 WHERE id = ?1",
            params![id, pending as i64],
        )?;
        Ok(())
    }

    /// Remove a one-off download entirely.
    pub fn delete_episode(&self, id: EpisodeId) -> Result<()> {
        self.conn()
            .execute("DELETE FROM episodes WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn mark_feed_seen(&self, feed_id: FeedId) -> Result<usize> {
        Ok(self.conn().execute(
            "UPDATE episodes SET is_new = 0 WHERE feed_id = ?1 AND is_new = 1",
            params![feed_id],
        )?)
    }

    /// Downloads that were in flight when the app last closed go back to
    /// "available"; their partial files are picked up again on retry.
    pub fn reset_interrupted(&self) -> Result<()> {
        self.conn().execute(
            "UPDATE episodes SET state = 'available' \
             WHERE state IN ('queued', 'downloading', 'processing')",
            [],
        )?;
        Ok(())
    }

    // ---- deduplication & shared device paths ----------------------------

    /// Find another episode that represents the same audio and is already on
    /// the phone (preferred) or already downloaded locally waiting to be sent.
    pub fn find_duplicate_episode(&self, target: &Episode) -> Result<Option<Episode>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(&format!(
            "SELECT {EPISODE_COLUMNS} {EPISODE_FROM} \
             WHERE e.id != ?1 \
               AND ((e.device_path IS NOT NULL AND e.remove_pending = 0) \
                    OR (e.state = 'downloaded' AND e.local_path IS NOT NULL)) \
             ORDER BY (e.device_path IS NULL), e.id"
        ))?;
        let candidates: Vec<Episode> = stmt
            .query_map(params![target.id], episode_from_row)?
            .collect::<rusqlite::Result<_>>()?;

        let norm = |s: &str| -> String {
            s.chars()
                .filter(|c| c.is_alphanumeric())
                .flat_map(char::to_lowercase)
                .collect()
        };
        let target_guid = target.guid.trim();
        let target_media = target
            .media_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let target_page = target
            .page_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());

        // 1. Exact identity match (guid, media_url, or page_url).
        for cand in &candidates {
            if !target_guid.is_empty()
                && !target_guid.starts_with("device:")
                && cand.guid == target_guid
            {
                return Ok(Some(cand.clone()));
            }
            if let Some(url) = target_media
                && cand.media_url.as_deref() == Some(url)
            {
                return Ok(Some(cand.clone()));
            }
            if let Some(url) = target_page
                && cand.page_url.as_deref() == Some(url)
            {
                return Ok(Some(cand.clone()));
            }
        }

        // 2. Normalized (artist/show, title) + duration window match for music
        //    tracks / songs (e.g. same song in two playlists or as a single).
        let target_title = norm(&target.title);
        let target_by = norm(target.by());
        if target_title.is_empty() || target_by.is_empty() {
            return Ok(None);
        }
        for cand in &candidates {
            if norm(&cand.title) != target_title || norm(cand.by()) != target_by {
                continue;
            }
            let duration_ok = match (target.duration_secs, cand.duration_secs) {
                (Some(a), Some(b)) => {
                    let (lo, hi) = crate::ytdlp::duration_window(a);
                    (lo..=hi).contains(&b)
                }
                _ => true,
            };
            if duration_ok {
                return Ok(Some(cand.clone()));
            }
        }
        Ok(None)
    }

    /// All episode ids currently pointing at `path` on the phone.
    pub fn episodes_with_device_path(&self, path: &str) -> Result<Vec<EpisodeId>> {
        let conn = self.conn();
        let mut stmt = conn.prepare("SELECT id FROM episodes WHERE device_path = ?1")?;
        let rows = stmt.query_map(params![path], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Clear `device_path` on every episode row referencing `path` (used when
    /// the physical file is deleted from the phone).
    pub fn clear_device_path_for_all(&self, path: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE episodes SET device_path = NULL, remove_pending = 0, sent_at = NULL, \
             listened = 0, playback_pos_secs = 0 \
             WHERE device_path = ?1",
            params![path],
        )?;
        Ok(())
    }

    /// Apply playback progress and listened flags mirrored from Kompakt Music
    /// (`device_path -> (listened, playback_pos_secs)`).
    pub fn apply_playback_states(
        &self,
        states: &std::collections::HashMap<String, (bool, u32)>,
    ) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE episodes SET listened = 0, playback_pos_secs = 0 \
             WHERE device_path IS NOT NULL",
            [],
        )?;
        {
            let mut stmt = tx.prepare(
                "UPDATE episodes SET listened = ?2, playback_pos_secs = ?3 \
                 WHERE device_path = ?1",
            )?;
            for (path, (listened, pos_secs)) in states {
                stmt.execute(params![path, *listened as i64, *pos_secs as i64])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    // ---- playlists ------------------------------------------------------

    pub fn playlists(&self) -> Result<Vec<Playlist>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT p.id, p.name, p.created_at, p.updated_at, \
                    (SELECT COUNT(*) FROM playlist_items pi WHERE pi.playlist_id = p.id), \
                    (SELECT COUNT(*) FROM playlist_items pi \
                     JOIN episodes e ON e.id = pi.episode_id \
                     WHERE pi.playlist_id = p.id AND e.device_path IS NOT NULL \
                       AND e.remove_pending = 0) \
             FROM playlists p ORDER BY p.name COLLATE NOCASE",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(Playlist {
                id: r.get(0)?,
                name: r.get(1)?,
                created_at: r.get(2)?,
                updated_at: r.get(3)?,
                track_count: r.get(4)?,
                on_device_count: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn playlist(&self, id: PlaylistId) -> Result<Option<Playlist>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT p.id, p.name, p.created_at, p.updated_at, \
                        (SELECT COUNT(*) FROM playlist_items pi WHERE pi.playlist_id = p.id), \
                        (SELECT COUNT(*) FROM playlist_items pi \
                         JOIN episodes e ON e.id = pi.episode_id \
                         WHERE pi.playlist_id = p.id AND e.device_path IS NOT NULL \
                           AND e.remove_pending = 0) \
                 FROM playlists p WHERE p.id = ?1",
                params![id],
                |r| {
                    Ok(Playlist {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        created_at: r.get(2)?,
                        updated_at: r.get(3)?,
                        track_count: r.get(4)?,
                        on_device_count: r.get(5)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn create_playlist(&self, name: &str) -> Result<PlaylistId> {
        let name = name.trim();
        anyhow::ensure!(!name.is_empty(), "Playlist name cannot be empty.");
        let ts = now();
        let conn = self.conn();
        conn.execute(
            "INSERT INTO playlists (name, created_at, updated_at) VALUES (?1, ?2, ?2)",
            params![name, ts],
        )
        .with_context(|| format!("a playlist named \"{name}\" already exists"))?;
        Ok(conn.last_insert_rowid())
    }

    pub fn rename_playlist(&self, id: PlaylistId, name: &str) -> Result<()> {
        let name = name.trim();
        anyhow::ensure!(!name.is_empty(), "Playlist name cannot be empty.");
        self.conn()
            .execute(
                "UPDATE playlists SET name = ?2, updated_at = ?3 WHERE id = ?1",
                params![id, name, now()],
            )
            .with_context(|| format!("a playlist named \"{name}\" already exists"))?;
        Ok(())
    }

    pub fn delete_playlist(&self, id: PlaylistId) -> Result<Option<String>> {
        let conn = self.conn();
        let name: Option<String> = conn
            .query_row(
                "SELECT name FROM playlists WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        conn.execute("DELETE FROM playlists WHERE id = ?1", params![id])?;
        Ok(name)
    }

    pub fn playlist_episodes(&self, id: PlaylistId) -> Result<Vec<Episode>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(&format!(
            "SELECT {EPISODE_COLUMNS} FROM playlist_items pi \
             JOIN episodes e ON e.id = pi.episode_id \
             LEFT JOIN feeds f ON f.id = e.feed_id \
             WHERE pi.playlist_id = ?1 \
             ORDER BY pi.position ASC, pi.added_at ASC"
        ))?;
        let rows = stmt.query_map(params![id], episode_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn add_to_playlist(&self, playlist_id: PlaylistId, episode_id: EpisodeId) -> Result<bool> {
        let conn = self.conn();
        let next_pos: i64 = conn.query_row(
            "SELECT COALESCE(MAX(position) + 1, 0) FROM playlist_items WHERE playlist_id = ?1",
            params![playlist_id],
            |r| r.get(0),
        )?;
        let ts = now();
        let changed = conn.execute(
            "INSERT OR IGNORE INTO playlist_items (playlist_id, episode_id, position, added_at) \
             VALUES (?1, ?2, ?3, ?4)",
            params![playlist_id, episode_id, next_pos, ts],
        )?;
        if changed > 0 {
            conn.execute(
                "UPDATE playlists SET updated_at = ?2 WHERE id = ?1",
                params![playlist_id, ts],
            )?;
        }
        Ok(changed > 0)
    }

    pub fn remove_from_playlist(
        &self,
        playlist_id: PlaylistId,
        episode_id: EpisodeId,
    ) -> Result<()> {
        let conn = self.conn();
        conn.execute(
            "DELETE FROM playlist_items WHERE playlist_id = ?1 AND episode_id = ?2",
            params![playlist_id, episode_id],
        )?;
        conn.execute(
            "UPDATE playlists SET updated_at = ?2 WHERE id = ?1",
            params![playlist_id, now()],
        )?;
        Ok(())
    }

    pub fn move_playlist_item(
        &self,
        playlist_id: PlaylistId,
        episode_id: EpisodeId,
        delta: i32,
    ) -> Result<()> {
        if delta == 0 {
            return Ok(());
        }
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let mut ids: Vec<EpisodeId> = {
            let mut stmt = tx.prepare(
                "SELECT episode_id FROM playlist_items WHERE playlist_id = ?1 \
                 ORDER BY position ASC, added_at ASC",
            )?;
            let rows = stmt.query_map(params![playlist_id], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let Some(pos) = ids.iter().position(|id| *id == episode_id) else {
            return Ok(());
        };
        let target =
            (pos as isize + delta as isize).clamp(0, ids.len().saturating_sub(1) as isize) as usize;
        if target == pos {
            return Ok(());
        }
        let item = ids.remove(pos);
        ids.insert(target, item);
        for (idx, ep_id) in ids.iter().enumerate() {
            tx.execute(
                "UPDATE playlist_items SET position = ?3 \
                 WHERE playlist_id = ?1 AND episode_id = ?2",
                params![playlist_id, ep_id, idx as i64],
            )?;
        }
        tx.execute(
            "UPDATE playlists SET updated_at = ?2 WHERE id = ?1",
            params![playlist_id, now()],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn playlists_for_episode(&self, episode_id: EpisodeId) -> Result<Vec<PlaylistId>> {
        let conn = self.conn();
        let mut stmt =
            conn.prepare("SELECT playlist_id FROM playlist_items WHERE episode_id = ?1")?;
        let rows = stmt.query_map(params![episode_id], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(title: &str) -> FeedMeta {
        FeedMeta {
            title: Some(title.to_string()),
            kind: Some(FeedKind::Podcast),
            ..FeedMeta::default()
        }
    }

    fn ep(guid: &str, title: &str, at: i64) -> NewEpisode {
        NewEpisode {
            guid: guid.into(),
            title: title.into(),
            published_at: Some(at),
            media_url: Some(format!("https://example.com/{guid}.mp3")),
            ..Default::default()
        }
    }

    #[test]
    fn upsert_inserts_once_and_updates_titles() {
        let store = Store::open_in_memory().unwrap();
        let feed = store
            .insert_feed("https://example.com/rss", &meta("Show"))
            .unwrap();

        let first = store
            .upsert_episodes(feed, &[ep("a", "One", 10), ep("b", "Two", 20)], false)
            .unwrap();
        assert_eq!(first, 2);

        let second = store
            .upsert_episodes(
                feed,
                &[ep("b", "Two (fixed)", 20), ep("c", "Three", 30)],
                true,
            )
            .unwrap();
        assert_eq!(second, 1);

        let episodes = store.episodes_for_feed(feed).unwrap();
        let titles: Vec<_> = episodes.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(titles, ["Three", "Two (fixed)", "One"]);
        assert!(episodes[0].is_new);
        assert!(!episodes[1].is_new);
        assert_eq!(episodes[0].show, "Show");
        assert_eq!(episodes[0].feed_kind, Some(FeedKind::Podcast));

        let feeds = store.feeds().unwrap();
        assert_eq!(feeds[0].episode_count, 3);
        assert_eq!(feeds[0].new_count, 1);
    }

    #[test]
    fn playlists_keep_their_own_order() {
        let store = Store::open_in_memory().unwrap();
        let feed = store
            .insert_feed(
                "https://example.com/list",
                &FeedMeta {
                    title: Some("Mix".into()),
                    kind: Some(FeedKind::Playlist),
                    ..FeedMeta::default()
                },
            )
            .unwrap();
        let track = |guid: &str, position: u32| NewEpisode {
            guid: guid.into(),
            title: guid.to_uppercase(),
            artist: Some(format!("artist of {guid}")),
            position: Some(position),
            ..Default::default()
        };
        store
            .upsert_episodes(feed, &[track("a", 0), track("b", 1), track("c", 2)], false)
            .unwrap();
        // The playlist was reordered at the source.
        store
            .upsert_episodes(feed, &[track("c", 0), track("a", 1), track("b", 2)], false)
            .unwrap();

        let episodes = store.episodes_for_feed(feed).unwrap();
        let order: Vec<_> = episodes.iter().map(|e| e.guid.as_str()).collect();
        assert_eq!(order, ["c", "a", "b"]);
        assert_eq!(episodes[0].by(), "artist of c");
        assert!(episodes[0].is_track());
        assert!(
            store.latest(10).unwrap().is_empty(),
            "tracks are not 'latest episodes'"
        );
    }

    #[test]
    fn untaken_episodes_can_be_dropped_but_taken_ones_stay() {
        let store = Store::open_in_memory().unwrap();
        let feed = store
            .insert_feed("https://example.com/rss", &meta("Show"))
            .unwrap();
        store
            .upsert_episodes(
                feed,
                &[ep("a", "A", 1), ep("b", "B", 2), ep("c", "C", 3)],
                false,
            )
            .unwrap();
        let by_guid = |guid: &str| {
            let all = store.episodes_for_feed(feed).unwrap();
            all.into_iter().find(|e| e.guid == guid).map(|e| e.id)
        };
        store
            .set_device_path(by_guid("b").unwrap(), Some("/phone/b.mp3"))
            .unwrap();

        let guids = ["a".to_string(), "b".to_string(), "zzz".to_string()];
        store.delete_untaken(feed, &guids).unwrap();
        assert!(by_guid("a").is_none());
        assert!(
            by_guid("b").is_some(),
            "it is on the phone, so it stays listed"
        );
        assert!(by_guid("c").is_some());
    }

    #[test]
    fn durations_are_filled_in_but_never_overwritten() {
        let store = Store::open_in_memory().unwrap();
        let feed = store
            .insert_feed("https://example.com/rss", &meta("Show"))
            .unwrap();
        let mut known = ep("a", "A", 1);
        known.duration_secs = Some(100);
        store
            .upsert_episodes(feed, &[known, ep("b", "B", 2)], false)
            .unwrap();

        let changed = store
            .fill_durations(
                feed,
                &[("a".into(), 999), ("b".into(), 60), ("x".into(), 5)],
            )
            .unwrap();
        assert_eq!(changed, 1);
        let episodes = store.episodes_for_feed(feed).unwrap();
        let length = |guid: &str| {
            episodes
                .iter()
                .find(|e| e.guid == guid)
                .unwrap()
                .duration_secs
        };
        assert_eq!(length("a"), Some(100));
        assert_eq!(length("b"), Some(60));
    }

    #[test]
    fn what_is_on_the_phone_is_remembered() {
        let store = Store::open_in_memory().unwrap();
        let feed = store
            .insert_feed("https://example.com/rss", &meta("Show"))
            .unwrap();
        store
            .upsert_episodes(feed, &[ep("a", "A", 1), ep("b", "B", 2)], false)
            .unwrap();
        let ids: Vec<_> = store
            .episodes_for_feed(feed)
            .unwrap()
            .iter()
            .map(|e| e.id)
            .collect();
        let (b, a) = (ids[0], ids[1]);

        // Downloaded, sent, local copy removed: still listed as taken.
        store.set_downloaded(a, Path::new("/tmp/a.mp3"), 5).unwrap();
        assert_eq!(store.pending_for_device().unwrap().len(), 1);
        store.set_device_path(a, Some("/phone/Show/A.mp3")).unwrap();
        store.clear_local(a).unwrap();
        assert!(store.pending_for_device().unwrap().is_empty());
        let taken = store.taken().unwrap();
        assert_eq!(taken.len(), 1);
        assert!(taken[0].on_device());
        assert_eq!(taken[0].state, EpisodeState::Available);
        assert_eq!(store.feeds().unwrap()[0].downloaded_count, 1);

        // Asked to be removed while the phone is away, then settled.
        store.set_remove_pending(a, true).unwrap();
        assert_eq!(store.pending_removals().unwrap().len(), 1);
        store.set_device_path(a, None).unwrap();
        assert!(store.pending_removals().unwrap().is_empty());
        assert!(store.taken().unwrap().is_empty());

        // A renamed file leaves its old copy to be cleaned up later.
        store.set_downloaded(b, Path::new("/tmp/b.mp3"), 5).unwrap();
        store
            .set_device_path(b, Some("/phone/Show/2026-01-01 B.mp3"))
            .unwrap();
        store.mark_device_stale(b).unwrap();
        let episode = store.episode(b).unwrap().unwrap();
        assert_eq!(episode.device_path, None);
        assert_eq!(
            episode.stale_device_path.as_deref(),
            Some("/phone/Show/2026-01-01 B.mp3")
        );
        assert!(episode.waiting_for_device());
    }

    #[test]
    fn unsubscribing_keeps_downloaded_episodes() {
        let store = Store::open_in_memory().unwrap();
        let feed = store
            .insert_feed("https://example.com/rss", &meta("Show"))
            .unwrap();
        store
            .upsert_episodes(feed, &[ep("a", "One", 10), ep("b", "Two", 20)], false)
            .unwrap();
        let kept = store.episodes_for_feed(feed).unwrap()[0].id;
        store
            .set_downloaded(kept, Path::new("/tmp/two.mp3"), 5)
            .unwrap();

        store.remove_feed(feed).unwrap();

        assert!(store.feeds().unwrap().is_empty());
        let taken = store.taken().unwrap();
        assert_eq!(taken.len(), 1);
        assert_eq!(taken[0].title, "Two");
        assert_eq!(taken[0].show, "Show");
        assert_eq!(taken[0].feed_id, None);
    }

    #[test]
    fn settings_round_trip_and_old_settings_still_load() {
        let store = Store::open_in_memory().unwrap();
        assert!(store.load_settings().unwrap().is_none());
        let settings = Settings {
            library_dir: "/music".into(),
            keep_local_copy: true,
            ..Settings::default()
        };
        store.save_settings(&settings).unwrap();
        assert_eq!(store.load_settings().unwrap(), Some(settings));

        // Written by the first release: unknown keys are ignored and new
        // ones take their defaults.
        store
            .conn()
            .execute(
                "UPDATE settings SET value = ?1 WHERE key = 'settings'",
                params![r#"{"library_dir":"/old","delete_after_send":false,"theme":"dark"}"#],
            )
            .unwrap();
        let loaded = store.load_settings().unwrap().unwrap();
        assert_eq!(loaded.library_dir, PathBuf::from("/old"));
        assert_eq!(loaded.theme, ThemeChoice::Dark);
        assert!(loaded.auto_send);
        assert!(loaded.skip_shorts);
    }

    #[test]
    fn a_database_from_the_first_release_is_upgraded() {
        let dir = std::env::temp_dir().join(format!("ferry-store-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("old.db");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(SCHEMA).unwrap();
            conn.execute_batch(
                "INSERT INTO feeds (id, url, title, kind, added_at) VALUES (1, 'u', 'Show', 'youtube', 0);
                 INSERT INTO episodes (feed_id, guid, title, created_at, device_path)
                 VALUES (1, 'g', 'Old episode', 0, '/phone/x.mp3');",
            )
            .unwrap();
        }
        let store = Store::open(&path).unwrap();
        let episodes = store.episodes_for_feed(1).unwrap();
        assert_eq!(episodes.len(), 1);
        assert_eq!(episodes[0].title, "Old episode");
        assert!(episodes[0].on_device());
        assert!(!episodes[0].remove_pending);
        assert_eq!(episodes[0].artist, None);
        drop(store);
        // Opening again must not try to repeat the upgrade.
        assert!(Store::open(&path).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn singles_are_not_duplicated() {
        let store = Store::open_in_memory().unwrap();
        let a = store.insert_single("https://youtu.be/x", false).unwrap();
        let b = store.insert_single("https://youtu.be/x", false).unwrap();
        assert_eq!(a, b);
        assert_eq!(store.taken().unwrap().len(), 1);
    }

    #[test]
    fn device_files_and_failed_queries_work() {
        let store = Store::open_in_memory().unwrap();
        let path = "/storage/emulated/0/Music/Singles/Bazzi - Mine.mp3";
        let a = store
            .insert_device_file(path, "Bazzi", "Mine", 2_909_601, Some(1_794_805_037))
            .unwrap();
        let b = store
            .insert_device_file(path, "Bazzi", "Mine", 2_909_601, Some(1_794_805_037))
            .unwrap();
        assert_eq!(a, b);
        let ep = store.episode(a).unwrap().unwrap();
        assert_eq!(ep.show, "Bazzi");
        assert_eq!(ep.title, "Mine");
        assert_eq!(ep.device_path.as_deref(), Some(path));
        assert_eq!(ep.size_bytes, Some(2_909_601));
        assert_eq!(ep.open_url(), None);

        let failed = store.insert_single("https://youtu.be/fail", false).unwrap();
        store
            .set_state(failed, EpisodeState::Failed, Some("bot check"))
            .unwrap();
        let list = store.failed().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, failed);
    }

    #[test]
    fn playlists_crud_reorder_and_dedup_work() {
        let store = Store::open_in_memory().unwrap();
        let f1 = store
            .insert_feed("https://example.com/pl1", &meta("List One"))
            .unwrap();
        let f2 = store
            .insert_feed("https://example.com/pl2", &meta("List Two"))
            .unwrap();
        let mut t1 = ep("spotify:track:111", "Midnight City", 10);
        t1.artist = Some("M83".into());
        t1.duration_secs = Some(243);
        let mut t2 = ep("spotify:track:222", "Intro", 20);
        t2.artist = Some("The xx".into());
        t2.duration_secs = Some(127);
        store.upsert_episodes(f1, &[t1.clone(), t2], false).unwrap();
        // Same song in a second playlist with slightly different punctuation.
        let mut t1_dup = ep("other:guid", "Midnight City!", 30);
        t1_dup.artist = Some("m83".into());
        t1_dup.duration_secs = Some(245);
        store.upsert_episodes(f2, &[t1_dup], false).unwrap();

        let eps1 = store.episodes_for_feed(f1).unwrap();
        let eps2 = store.episodes_for_feed(f2).unwrap();
        let e_a = eps1
            .iter()
            .find(|e| e.guid == "spotify:track:111")
            .unwrap()
            .id;
        let e_b = eps1
            .iter()
            .find(|e| e.guid == "spotify:track:222")
            .unwrap()
            .id;
        let e_dup = eps2[0].id;

        store
            .set_device_path(
                e_a,
                Some("/storage/emulated/0/Music/M83 - Midnight City.mp3"),
            )
            .unwrap();
        let found = store
            .find_duplicate_episode(&store.episode(e_dup).unwrap().unwrap())
            .unwrap()
            .expect("should match existing track on device by normalized artist+title+duration");
        assert_eq!(found.id, e_a);

        // Playlists CRUD and reorder.
        let pid = store.create_playlist("Driving").unwrap();
        assert!(store.add_to_playlist(pid, e_a).unwrap());
        assert!(
            !store.add_to_playlist(pid, e_a).unwrap(),
            "no duplicate playlist entries"
        );
        assert!(store.add_to_playlist(pid, e_b).unwrap());
        assert_eq!(
            store
                .playlist_episodes(pid)
                .unwrap()
                .iter()
                .map(|e| e.id)
                .collect::<Vec<_>>(),
            vec![e_a, e_b]
        );
        store.move_playlist_item(pid, e_b, -1).unwrap();
        assert_eq!(
            store
                .playlist_episodes(pid)
                .unwrap()
                .iter()
                .map(|e| e.id)
                .collect::<Vec<_>>(),
            vec![e_b, e_a]
        );
        store.rename_playlist(pid, "Night Drive").unwrap();
        let pls = store.playlists().unwrap();
        assert_eq!(pls.len(), 1);
        assert_eq!(pls[0].name, "Night Drive");
        assert_eq!(pls[0].track_count, 2);
        assert_eq!(pls[0].on_device_count, 1);

        store.remove_from_playlist(pid, e_a).unwrap();
        assert_eq!(store.playlist_episodes(pid).unwrap().len(), 1);
        store.delete_playlist(pid).unwrap();
        assert!(store.playlists().unwrap().is_empty());
    }
}
