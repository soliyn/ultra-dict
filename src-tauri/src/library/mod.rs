//! The Library: the one place that owns dictionaries, the headword index,
//! search, articles, resources and history (`docs/spec-v1.md`).
//!
//! Everything is persisted in one SQLite database. Callers (Tauri commands,
//! tests) use only this module's types; SQLite and the format layer stay
//! behind it.

mod fold;
mod indexer;
mod resource;
mod suggest;

use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use crate::format::{self, Dictionary, EntryLocator, FormatError};
use fold::fold;

pub use indexer::{IndexEvent, Indexer, IndexerHandle, Progress};
// What a file declares about itself, as `DictionaryDetails` reports it. Plain
// data, so it is shared rather than copied into types of the library's own.
pub use crate::format::{Encryption, FileDetails};

/// Schema version written to `PRAGMA user_version`.
const SCHEMA_VERSION: i64 = 6;

/// `MIGRATIONS[n]` upgrades a schema-version `n + 1` database to `n + 2`.
/// A new database gets `schema.sql`, which is already the latest version.
const MIGRATIONS: &[&str] = &[
    // 1 → 2: per-dictionary "Allow scripts".
    "ALTER TABLE dictionaries ADD COLUMN allow_scripts INTEGER NOT NULL DEFAULT 0;",
    // 2 → 3: the user's own name for a dictionary.
    "ALTER TABLE dictionaries ADD COLUMN user_title TEXT;",
    // 3 → 4: remembered folders, for rescanning.
    "CREATE TABLE folders (id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE);",
    // 4 → 5: background indexing tells its runs apart.
    "ALTER TABLE dictionaries ADD COLUMN index_run INTEGER NOT NULL DEFAULT 0;",
    // 5 → 6: dictionary icons, found when indexing.
    "ALTER TABLE dictionaries ADD COLUMN icon_path TEXT;",
];
const _: () = assert!(MIGRATIONS.len() as i64 == SCHEMA_VERSION - 1);

/// Dictionary readers opened so far, for articles and resources, shared
/// with the [`Indexer`]. Startup never opens them; each is opened on first
/// use.
type Readers = Arc<Mutex<HashMap<DictionaryId, Arc<dyn Dictionary>>>>;

/// The user's dictionary collection and its index.
///
/// Adding a dictionary only records it, with [`Status::Indexing`]. An
/// [`Indexer`] (see [`Library::indexer`]) reads its headwords on its own
/// database connection, so the library stays usable meanwhile.
pub struct Library {
    db: Connection,
    /// The database file, for the indexer's own connection.
    path: PathBuf,
    readers: Readers,
    /// The last query's count of matches besides its exact spelling, so
    /// paging through one query counts only once.
    rest_count: Mutex<Option<CountCache>>,
}

/// A [`Library::search`] count, and what it was counted for.
struct CountCache {
    query: String,
    /// The database's state when counted: see [`Library::db_state`].
    state: (i64, i64),
    count: i64,
}

impl Library {
    /// Opens the library database at `path`, creating the file, its parent
    /// directories and the schema if they don't exist yet.
    pub fn open(path: &Path) -> Result<Self, LibraryError> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        let mut library = Self {
            db: connect(path)?,
            path: path.to_owned(),
            readers: Readers::default(),
            rest_count: Mutex::default(),
        };
        library.migrate()?;
        library.recover_interrupted()?;
        Ok(library)
    }

    /// Indexing that was under way when the app last stopped never finished:
    /// those dictionaries need reindexing, and lose what was written.
    fn recover_interrupted(&mut self) -> Result<(), LibraryError> {
        let tx = self.db.transaction()?;
        tx.execute(
            "DELETE FROM headwords WHERE dictionary_id IN
                 (SELECT id FROM dictionaries WHERE status = 'indexing')",
            [],
        )?;
        tx.execute(
            "UPDATE dictionaries SET status = 'needs_reindex', index_run = index_run + 1
             WHERE status = 'indexing'",
            [],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// An indexer for this library. It indexes the dictionaries waiting with
    /// [`Status::Indexing`], on its own connection to the database. Use one
    /// indexer per library, created after opening it.
    pub fn indexer(&self) -> Result<Indexer, LibraryError> {
        Ok(Indexer::new(connect(&self.path)?, Arc::clone(&self.readers)))
    }

    fn migrate(&mut self) -> Result<(), LibraryError> {
        let version: i64 = self.db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version > SCHEMA_VERSION {
            return Err(LibraryError::NewerSchema(version));
        }
        if version == SCHEMA_VERSION {
            return Ok(());
        }
        let tx = self.db.transaction()?;
        if version == 0 {
            tx.execute_batch(include_str!("schema.sql"))?;
        } else {
            for step in &MIGRATIONS[(version - 1) as usize..] {
                tx.execute_batch(step)?;
            }
        }
        tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        tx.commit()?;
        Ok(())
    }

    /// Adds the dictionary file at `path`, waiting to be indexed: it has
    /// [`Status::Indexing`], and the file name as its title until then.
    ///
    /// The file is referenced in place. Adding a file that is already in the
    /// library changes nothing and returns the existing record, however the
    /// path is spelled (`.`, `..`, links, letter case on Windows).
    ///
    /// A file the indexer can't use stays in the library with
    /// [`Status::Error`], so the user sees why. `Err` means the library
    /// itself (the database) failed.
    pub fn add_file(&mut self, path: &Path) -> Result<DictionaryInfo, LibraryError> {
        let path = normalize(path)?;
        Ok(self.add_normalized(&path)?.0)
    }

    /// Adds every dictionary file in the folder at `path` and its subfolders,
    /// as [`add_file`](Self::add_file) would (waiting to be indexed), in path
    /// order, and remembers
    /// the folder for [`rescan_folder`](Self::rescan_folder).
    ///
    /// Files already in the library are skipped, so adding a folder again (or
    /// one inside an added folder) only picks up what is new. Linked
    /// subfolders are not followed. A folder that can't be read is an `Err`,
    /// and nothing is recorded; unreadable subfolders are skipped.
    pub fn add_folder(&mut self, path: &Path) -> Result<FolderScan, LibraryError> {
        let path = dunce::canonicalize(path).map_err(|e| folder_error(path, e))?;
        let files = find_dictionary_files(&path)?;
        let path_text = path_text(&path)?;
        self.db.execute(
            "INSERT INTO folders (path) VALUES (?1) ON CONFLICT (path) DO NOTHING",
            [path_text],
        )?;
        let id = self
            .db
            .query_row("SELECT id FROM folders WHERE path = ?1", [path_text], |row| row.get(0))?;
        let folder = FolderInfo { id: FolderId(id), path };
        self.add_found(folder, files)
    }

    /// Scans a remembered folder again and adds the dictionary files placed
    /// there since (or removed from the library since: rescanning brings them
    /// back). Dictionaries already in the library are left as they are.
    ///
    /// A folder that can't be read any more is an `Err`; it stays remembered.
    pub fn rescan_folder(&mut self, id: FolderId) -> Result<FolderScan, LibraryError> {
        let folder = self
            .folders()?
            .into_iter()
            .find(|f| f.id == id)
            .ok_or(LibraryError::UnknownFolder(id))?;
        let files = find_dictionary_files(&folder.path)?;
        self.add_found(folder, files)
    }

    /// Every remembered folder, in the order added.
    pub fn folders(&self) -> Result<Vec<FolderInfo>, LibraryError> {
        let mut stmt = self.db.prepare_cached("SELECT id, path FROM folders ORDER BY id")?;
        let rows = stmt.query_map([], |row| {
            Ok(FolderInfo {
                id: FolderId(row.get(0)?),
                path: PathBuf::from(row.get::<_, String>(1)?),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Forgets folder `id`, so it is no longer offered for rescanning, and
    /// returns the remaining folders. The dictionaries found in it stay in
    /// the library.
    pub fn remove_folder(&mut self, id: FolderId) -> Result<Vec<FolderInfo>, LibraryError> {
        if self.db.execute("DELETE FROM folders WHERE id = ?1", [id.0])? == 0 {
            return Err(LibraryError::UnknownFolder(id));
        }
        self.folders()
    }

    /// Adds each of `files` (normalized) that isn't in the library yet.
    fn add_found(
        &mut self,
        folder: FolderInfo,
        files: Vec<PathBuf>,
    ) -> Result<FolderScan, LibraryError> {
        let mut added = Vec::new();
        for file in files {
            let (info, new) = self.add_normalized(&normalize(&file)?)?;
            if new {
                added.push(info);
            }
        }
        Ok(FolderScan { folder, added })
    }

    /// [`add_file`](Self::add_file) for a [`normalize`]d path. The flag says
    /// whether the dictionary is new (false: it was already in the library).
    fn add_normalized(&mut self, path: &Path) -> Result<(DictionaryInfo, bool), LibraryError> {
        let path_text = path_text(path)?;
        if let Some(existing) = self.find_by_path(path_text)? {
            return Ok((existing, false));
        }

        self.db.execute(
            "INSERT INTO dictionaries (path, title, position, enabled, status)
             VALUES (?1, ?2, (SELECT COALESCE(MAX(position) + 1, 0) FROM dictionaries), 1,
                     'indexing')",
            params![path_text, format::display_title(None, path)],
        )?;
        let id = DictionaryId(self.db.last_insert_rowid());
        Ok((self.get(id)?, true))
    }

    /// Indexes dictionary `id` again from its file, whatever its status. It
    /// has [`Status::Indexing`] (not searchable) until an [`Indexer`] is
    /// done; its settings (name, order, enabled, scripts) are kept. A run
    /// already under way starts over.
    pub fn reindex(&mut self, id: DictionaryId) -> Result<DictionaryInfo, LibraryError> {
        self.db.execute(
            "UPDATE dictionaries SET status = 'indexing', error = NULL, index_run = index_run + 1
             WHERE id = ?1",
            [id.0],
        )?;
        self.get(id)
    }

    /// Brings the library in line with the files on disk; run it at startup.
    /// Returns the dictionaries it changed, in library order.
    ///
    /// Each dictionary's file is compared with the size and modification
    /// time recorded when it was indexed. A file that changed is queued for
    /// reindexing ([`Status::Indexing`]), whether its dictionary was ready or
    /// had failed, as is one that is back after being missing. A file that is
    /// gone gets [`Status::Missing`] and loses its headwords. Settings (name,
    /// order, enabled, scripts) are kept either way. Dictionaries waiting to
    /// be indexed, and those needing reindexing, are only checked for being
    /// missing. Nothing watches the files in between.
    pub fn check_files(&mut self) -> Result<Vec<DictionaryInfo>, LibraryError> {
        /// A dictionary's file as the database records it.
        struct OnRecord {
            id: DictionaryId,
            path: String,
            status: String,
            /// Size and modification time (ns) when indexed.
            stamp: (Option<i64>, Option<i64>),
        }
        let rows: Vec<OnRecord> = {
            let mut stmt = self.db.prepare_cached(
                "SELECT id, path, status, file_size, file_mtime_ns FROM dictionaries
                 ORDER BY position, id",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok(OnRecord {
                    id: DictionaryId(row.get(0)?),
                    path: row.get(1)?,
                    status: row.get(2)?,
                    stamp: (row.get(3)?, row.get(4)?),
                })
            })?;
            rows.collect::<Result<_, _>>()?
        };

        let mut changed = Vec::new();
        let tx = self.db.transaction()?;
        for OnRecord { id, path, status, stamp } in rows {
            let now = FileStamp::read(Path::new(&path));
            let action = match (now, status.as_str()) {
                (None, "missing") => continue,
                (None, _) => "missing",
                (Some(_), "missing") => "indexing",
                (Some(now), "ready" | "error") => {
                    if stamp == (Some(now.size as i64), Some(now.modified_ns())) {
                        continue;
                    }
                    "indexing"
                }
                (Some(_), _) => continue,
            };
            tx.execute(
                "UPDATE dictionaries SET status = ?2, error = NULL, index_run = index_run + 1
                 WHERE id = ?1",
                params![id.0, action],
            )?;
            // A missing dictionary isn't searchable; a changed one is read
            // again from the start.
            tx.execute("DELETE FROM headwords WHERE dictionary_id = ?1", [id.0])?;
            changed.push(id);
        }
        tx.commit()?;

        let mut readers = self.lock_readers();
        for id in &changed {
            readers.remove(id);
        }
        drop(readers);
        changed.into_iter().map(|id| self.get(id)).collect()
    }

    /// Points dictionary `id` at the file `path` instead (for one that went
    /// [`Status::Missing`] after being moved, say) and queues it for
    /// indexing from there. Its settings (name, order, enabled, scripts) are
    /// kept.
    ///
    /// A file that is already in the library as another dictionary is an
    /// `Err`; relocating to the dictionary's own path just reindexes it.
    pub fn relocate(&mut self, id: DictionaryId, path: &Path) -> Result<DictionaryInfo, LibraryError> {
        let path = normalize(path)?;
        let path_text = path_text(&path)?;
        if let Some(other) = self.find_by_path(path_text)?.filter(|d| d.id != id) {
            return Err(LibraryError::AlreadyInLibrary(path, other.title));
        }
        let tx = self.db.transaction()?;
        let changed = tx.execute(
            "UPDATE dictionaries
             SET path = ?2, status = 'indexing', error = NULL, index_run = index_run + 1
             WHERE id = ?1",
            params![id.0, path_text],
        )?;
        if changed == 0 {
            return Err(LibraryError::UnknownDictionary(id));
        }
        tx.execute("DELETE FROM headwords WHERE dictionary_id = ?1", [id.0])?;
        tx.commit()?;
        self.lock_readers().remove(&id);
        self.get(id)
    }

    /// Stops indexing dictionary `id`, whether it is waiting or under way.
    /// It is left with [`Status::NeedsReindex`] and no headwords. A
    /// dictionary that isn't being indexed is left as it is.
    pub fn cancel_indexing(&mut self, id: DictionaryId) -> Result<DictionaryInfo, LibraryError> {
        let tx = self.db.transaction()?;
        let cancelled = tx.execute(
            "UPDATE dictionaries SET status = 'needs_reindex', index_run = index_run + 1
             WHERE id = ?1 AND status = 'indexing'",
            [id.0],
        )?;
        if cancelled > 0 {
            tx.execute("DELETE FROM headwords WHERE dictionary_id = ?1", [id.0])?;
        }
        tx.commit()?;
        self.get(id)
    }

    /// Every dictionary in library order.
    pub fn dictionaries(&self) -> Result<Vec<DictionaryInfo>, LibraryError> {
        let mut stmt = self
            .db
            .prepare_cached(&format!("{SELECT_INFO} ORDER BY d.position, d.id"))?;
        let rows = stmt.query_map([], DictionaryInfo::from_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Changes whenever the database may have: `PRAGMA data_version` moves
    /// when another connection (the indexer's) commits, and
    /// `total_changes()` when this one writes. Anything kept from a query is
    /// still good while this stays the same.
    fn db_state(&self) -> Result<(i64, i64), LibraryError> {
        Ok(self
            .db
            .prepare_cached("SELECT data_version, total_changes() FROM pragma_data_version")?
            .query_row([], |row| Ok((row.get(0)?, row.get(1)?)))?)
    }

    /// Headwords whose folded form starts with the folded `query`, across
    /// every enabled, ready dictionary: one row per distinct spelling.
    ///
    /// A headword spelled exactly like `query` comes first. The rest are in
    /// case- and diacritic-insensitive order; spellings that fold alike are
    /// ordered by code point (`Polish` before `polish`). An empty query
    /// matches everything, paging through the whole index from the start.
    ///
    /// When nothing matches, the page offers "did you mean" suggestions
    /// instead: see [`SearchPage::suggestions`].
    pub fn search(
        &self,
        query: &str,
        offset: usize,
        limit: usize,
    ) -> Result<SearchPage, LibraryError> {
        // The query is the user's own words: debug and trace only.
        let _span = tracing::debug_span!("search", query, offset, limit).entered();
        let folded = fold(query);
        // Every key starting with `folded` sorts below this bound: U+10FFFF
        // is the largest code point (and a noncharacter, absent from text).
        let upper = format!("{folded}\u{10FFFF}");

        let exact = !query.is_empty() && {
            let started = Instant::now();
            let sql = format!(
                "SELECT EXISTS (SELECT 1 FROM headwords h
                 WHERE h.folded = ?1 AND h.headword = ?2 AND {SEARCHABLE})"
            );
            tracing::trace!(%sql, ?folded, "exact match");
            let exact = self
                .db
                .prepare_cached(&sql)?
                .query_row(params![folded, query], |row| row.get::<_, bool>(0))?;
            tracing::debug!(exact, elapsed = ?started.elapsed(), "exact match");
            exact
        };

        // The exact match is row 0; the other matches follow in index order,
        // which needs no sort however many rows match.
        let mut items = Vec::with_capacity(limit.min(1000));
        let (rest_offset, rest_limit) = match (exact, offset) {
            (true, 0) => {
                if limit > 0 {
                    items.push(query.to_owned());
                }
                (0, limit.saturating_sub(1))
            }
            (true, _) => (offset - 1, limit),
            (false, _) => (offset, limit),
        };

        // One row per spelling in the folded prefix range `?1..?2`, except
        // the exact spelling `?3`, grouped in index order.
        let other_matches = format!(
            "FROM headwords h
             WHERE h.folded >= ?1 AND h.folded < ?2 AND h.headword <> ?3 AND {SEARCHABLE}
             GROUP BY h.folded, h.headword"
        );
        // Counting can take seconds on a large library, and paging through
        // one query asks for the same count again and again.
        let started = Instant::now();
        let state = self.db_state()?;
        let mut cache = self.rest_count.lock().unwrap_or_else(PoisonError::into_inner);
        let (rest_count, cached) = match cache.as_ref() {
            Some(c) if c.query == query && c.state == state => (c.count, true),
            _ => {
                let sql = format!("SELECT COUNT(*) FROM (SELECT 1 {other_matches})");
                tracing::trace!(%sql, ?folded, ?upper, "count");
                let count: i64 = self
                    .db
                    .prepare_cached(&sql)?
                    .query_row(params![folded, upper, query], |row| row.get(0))?;
                *cache = Some(CountCache { query: query.to_owned(), state, count });
                (count, false)
            }
        };
        drop(cache);
        tracing::debug!(count = rest_count, cached, elapsed = ?started.elapsed(), "count");

        let started = Instant::now();
        let sql = format!(
            "SELECT h.headword {other_matches} ORDER BY h.folded, h.headword LIMIT ?4 OFFSET ?5"
        );
        tracing::trace!(%sql, ?folded, ?upper, rest_limit, rest_offset, "page");
        let mut page = self.db.prepare_cached(&sql)?;
        let rows = page.query_map(
            params![folded, upper, query, to_sql_int(rest_limit), to_sql_int(rest_offset)],
            |row| row.get::<_, String>(0),
        )?;
        let before = items.len();
        for row in rows {
            items.push(row?);
        }
        tracing::debug!(rows = items.len() - before, elapsed = ?started.elapsed(), "page");

        let total_count = rest_count as u64 + u64::from(exact);
        let suggestions = if total_count == 0 && !folded.is_empty() {
            self.suggestions(&folded)?
        } else {
            Vec::new()
        };
        Ok(SearchPage { items, total_count, suggestions })
    }

    /// Searchable headwords close to `folded`, a folded query nothing
    /// matches, closest first.
    ///
    /// Candidates share a prefix with the query: the shortest prefix (one
    /// character shorter than the query at most, one character at least)
    /// that leaves no more than [`SUGGESTION_CANDIDATES`] spellings, so the
    /// scan stays short in a dictionary of millions of headwords. A typo in
    /// the first character therefore finds nothing. Of those, the spellings
    /// within [`suggest::max_distance`] edits of the query are kept, nearest
    /// first, then in index order.
    fn suggestions(&self, folded: &str) -> Result<Vec<String>, LibraryError> {
        let query: Vec<char> = folded.chars().collect();
        let mut stmt = self.db.prepare_cached(&format!(
            "SELECT h.folded, h.headword FROM headwords h
             WHERE h.folded >= ?1 AND h.folded < ?2 AND {SEARCHABLE}
             GROUP BY h.folded, h.headword ORDER BY h.folded, h.headword LIMIT ?3"
        ))?;
        // Widen the prefix one character at a time, while the candidates fit.
        let mut candidates: Vec<(String, String)> = Vec::new();
        for len in (1..query.len()).rev() {
            let prefix: String = query[..len].iter().collect();
            let upper = format!("{prefix}\u{10FFFF}");
            let rows = stmt.query_map(
                params![prefix, upper, to_sql_int(SUGGESTION_CANDIDATES + 1)],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
            )?;
            let mut found = rows.collect::<Result<Vec<_>, _>>()?;
            if found.len() > SUGGESTION_CANDIDATES {
                // Too many: keep the narrower prefix's, if it had any.
                if candidates.is_empty() {
                    found.truncate(SUGGESTION_CANDIDATES);
                    candidates = found;
                }
                break;
            }
            candidates = found;
        }

        let max = suggest::max_distance(query.len());
        let mut close: Vec<(usize, String, String)> = candidates
            .into_iter()
            .filter_map(|(key, spelling)| {
                suggest::distance(&query, &key, max).map(|d| (d, key, spelling))
            })
            .collect();
        close.sort();
        close.truncate(MAX_SUGGESTIONS);
        Ok(close.into_iter().map(|(_, _, spelling)| spelling).collect())
    }

    /// Every entry for exactly `headword` (case and diacritics significant),
    /// one section per enabled, ready dictionary that has it, in library
    /// order. Each section lists its entries in file order.
    ///
    /// Entries are raw HTML. A redirect entry (MDict `@@@LINK=go`) is
    /// replaced by the entries of its target in the same dictionary, followed
    /// for up to 5 hops; the section records the final target, unless it
    /// also shows entries of the headword's own. A redirect that loops, goes on too long or leads nowhere is
    /// left out, and a section left with nothing says why. A headword no
    /// dictionary has gives an article with no sections.
    ///
    /// The article also lists the other spellings that fold like `headword`
    /// (`résumé` for `resume`), whether or not it has sections itself.
    pub fn article(&self, headword: &str) -> Result<Article, LibraryError> {
        let mut stmt = self.db.prepare_cached(&format!(
            "SELECT d.id, COALESCE(d.user_title, d.title), d.path, d.allow_scripts, h.locator
             FROM headwords h JOIN dictionaries d ON d.id = h.dictionary_id
             WHERE h.folded = ?1 AND h.headword = ?2 AND d.enabled AND d.status = 'ready'
             ORDER BY d.position, d.id, {LOCATOR_ORDER}"
        ))?;
        let rows = stmt.query_map(params![fold(headword), headword], |row| {
            Ok((
                DictionaryId(row.get(0)?),
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, bool>(3)?,
                EntryLocator::from_raw(row.get::<_, i64>(4)? as u64),
            ))
        })?;

        /// One dictionary's matching entries, before they are read.
        struct Found {
            id: DictionaryId,
            title: String,
            path: String,
            allow_scripts: bool,
            locators: Vec<EntryLocator>,
        }

        // Rows arrive grouped by dictionary.
        let mut found: Vec<Found> = Vec::new();
        for row in rows {
            let (id, title, path, allow_scripts, locator) = row?;
            match found.last_mut() {
                Some(last) if last.id == id => last.locators.push(locator),
                _ => found.push(Found { id, title, path, allow_scripts, locators: vec![locator] }),
            }
        }

        let mut sections = Vec::with_capacity(found.len());
        for Found { id, title, path, allow_scripts, locators } in found {
            let resolved = match self.reader(id, Path::new(&path)) {
                Ok(dict) => self.resolve(id, dict.as_ref(), headword, locators)?,
                Err(e) => Err(e.to_string()),
            };
            let (entries, redirect) = match resolved {
                Ok(Resolved { entries, redirect, .. }) => (Ok(entries), redirect),
                Err(message) => (Err(message), None),
            };
            sections.push(ArticleSection {
                dictionary_id: id,
                dictionary_title: title,
                allow_scripts,
                redirect,
                entries,
            });
        }
        Ok(Article { sections, see_also: self.see_also(headword)? })
    }

    /// Every searchable spelling that folds like `headword`, except
    /// `headword` itself, in search order.
    fn see_also(&self, headword: &str) -> Result<Vec<String>, LibraryError> {
        let mut stmt = self.db.prepare_cached(&format!(
            "SELECT h.headword FROM headwords h
             WHERE h.folded = ?1 AND h.headword <> ?2 AND {SEARCHABLE}
             GROUP BY h.headword ORDER BY h.headword"
        ))?;
        let rows = stmt.query_map(params![fold(headword), headword], |row| row.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The article a hover lookup shows for `word` (docs/spec-v2.md, "The
    /// word and its article"): the first enabled, ready dictionary in list
    /// order that has a headword folding exactly like `word` (no prefix
    /// match), sound archives skipped. In that dictionary the headword is
    /// `word`'s own spelling if it has it, else the first spelling folding
    /// alike, with redirects followed as in [`article`](Self::article). A
    /// dictionary that can't be read, or whose entries are all broken
    /// redirects, is passed over. `None` if no dictionary has the word.
    pub fn hover_article(&self, word: &str) -> Result<Option<HoverArticle>, LibraryError> {
        self.hover_article_preferring(word, None)
    }

    /// As [`hover_article`](Self::hover_article), but from dictionary
    /// `preferred` first, if given: the hover popup refetching a step it
    /// showed from that dictionary. If `preferred` no longer gives the word
    /// (removed, disabled, not ready, or without it now), the usual choice.
    pub fn hover_article_preferring(
        &self,
        word: &str,
        preferred: Option<DictionaryId>,
    ) -> Result<Option<HoverArticle>, LibraryError> {
        let mut stmt = self.db.prepare_cached(&format!(
            "SELECT d.id, COALESCE(d.user_title, d.title), d.path, d.allow_scripts,
                    d.icon_path IS NOT NULL, h.headword, h.locator
             FROM headwords h JOIN dictionaries d ON d.id = h.dictionary_id
             WHERE h.folded = ?1 AND d.enabled AND d.status = 'ready'
             ORDER BY d.position, d.id, h.headword <> ?2, h.headword, {LOCATOR_ORDER}"
        ))?;
        /// One dictionary's first spelling and its entries, before they are read.
        struct Candidate {
            id: DictionaryId,
            title: String,
            path: String,
            allow_scripts: bool,
            has_icon: bool,
            headword: String,
            locators: Vec<EntryLocator>,
        }

        // One row per entry, each as a candidate of its own.
        let rows = stmt.query_map(params![fold(word), word], |row| {
            Ok(Candidate {
                id: DictionaryId(row.get(0)?),
                title: row.get(1)?,
                path: row.get(2)?,
                allow_scripts: row.get(3)?,
                has_icon: row.get(4)?,
                headword: row.get(5)?,
                locators: vec![EntryLocator::from_raw(row.get::<_, i64>(6)? as u64)],
            })
        })?;

        // Rows arrive grouped by dictionary, its first spelling first.
        let mut candidates: Vec<Candidate> = Vec::new();
        for row in rows {
            let row = row?;
            match candidates.last_mut() {
                Some(last) if last.id == row.id => {
                    if last.headword == row.headword {
                        last.locators.extend(row.locators);
                    }
                }
                _ if format::is_sound_archive(Path::new(&row.path)) => {}
                _ => candidates.push(row),
            }
        }

        if let Some(at) = candidates.iter().position(|c| Some(c.id) == preferred) {
            let first = candidates.remove(at);
            candidates.insert(0, first);
        }

        for Candidate { id, title, path, allow_scripts, has_icon, headword, locators } in candidates {
            let dict = match self.reader(id, Path::new(&path)) {
                Ok(dict) => dict,
                Err(e) => {
                    tracing::warn!("hover lookup can't read {path}: {e}");
                    continue;
                }
            };
            let Ok(Resolved { entries, redirect, .. }) = self.resolve(id, dict.as_ref(), &headword, locators)? else {
                continue;
            };
            let section = ArticleSection {
                dictionary_id: id,
                dictionary_title: title,
                allow_scripts,
                redirect,
                entries: Ok(entries),
            };
            return Ok(Some(HoverArticle { headword, has_icon, section }));
        }
        Ok(None)
    }

    /// Reads `headword`'s entries at `locators` from dictionary `id`,
    /// following redirects. The inner `Err` is the section's message: the
    /// file can't be read, or every entry is a broken redirect.
    fn resolve(
        &self,
        id: DictionaryId,
        dict: &dyn Dictionary,
        headword: &str,
        locators: Vec<EntryLocator>,
    ) -> Result<Result<Resolved, String>, LibraryError> {
        let mut resolved = Resolved::default();
        for locator in locators {
            let mut chain = vec![headword.to_owned()];
            match self.follow(id, dict, &mut chain, locator, &mut resolved) {
                Ok(()) => {}
                Err(Unresolved::Read(e)) => return Ok(Err(e.to_string())),
                Err(Unresolved::Library(e)) => return Err(e),
            }
        }
        // A section that shows some of the headword's own entries isn't
        // labelled as a redirect.
        if resolved.own_entry {
            resolved.redirect = None;
        }
        match resolved.broken.take() {
            Some(broken) if resolved.entries.is_empty() => Ok(Err(broken)),
            _ => Ok(Ok(resolved)),
        }
    }

    /// Adds the entry at `locator` to `resolved`, or what it redirects to.
    /// `chain` holds the headwords that led here, this entry's own last.
    fn follow(
        &self,
        id: DictionaryId,
        dict: &dyn Dictionary,
        chain: &mut Vec<String>,
        locator: EntryLocator,
        resolved: &mut Resolved,
    ) -> Result<(), Unresolved> {
        let html = dict.entry(locator).map_err(Unresolved::Read)?;
        let Some(target) = dict.redirect_target(&html) else {
            // Two redirects to one entry show it once.
            if !resolved.seen.contains(&locator) {
                resolved.seen.push(locator);
                resolved.entries.push(html);
                if chain.len() == 1 {
                    resolved.own_entry = true;
                } else if resolved.redirect.is_none() {
                    resolved.redirect = chain.last().cloned();
                }
            }
            return Ok(());
        };

        let Some((spelling, locators)) = self.redirect_entries(id, target)? else {
            resolved.broken.get_or_insert_with(|| {
                format!("the entry redirects to \"{target}\", which this dictionary doesn't have")
            });
            return Ok(());
        };
        let looped = chain.contains(&spelling);
        let hops = chain.len() - 1;
        chain.push(spelling);
        if looped {
            resolved.broken.get_or_insert_with(|| {
                format!("the entry's redirects go round in a loop: {}", chain.join(" → "))
            });
        } else if hops == MAX_REDIRECTS {
            resolved.broken.get_or_insert_with(|| {
                format!(
                    "the entry leads through more than {MAX_REDIRECTS} redirects: {}",
                    chain.join(" → ")
                )
            });
        } else {
            for locator in locators {
                self.follow(id, dict, chain, locator, resolved)?;
            }
        }
        chain.pop();
        Ok(())
    }

    /// The entries a redirect to `target` reaches in dictionary `id`, with
    /// the headword's spelling: `target` exactly if the dictionary has it,
    /// else the first spelling that folds alike. `None` if neither exists.
    fn redirect_entries(
        &self,
        id: DictionaryId,
        target: &str,
    ) -> Result<Option<(String, Vec<EntryLocator>)>, LibraryError> {
        let mut stmt = self.db.prepare_cached(&format!(
            "SELECT headword, locator FROM headwords h
             WHERE dictionary_id = ?1 AND folded = ?2
             ORDER BY headword <> ?3, headword, {LOCATOR_ORDER}"
        ))?;
        let rows = stmt.query_map(params![id.0, fold(target), target], |row| {
            Ok((row.get::<_, String>(0)?, EntryLocator::from_raw(row.get::<_, i64>(1)? as u64)))
        })?;
        let mut found: Option<(String, Vec<EntryLocator>)> = None;
        for row in rows {
            let (spelling, locator) = row?;
            match &mut found {
                None => found = Some((spelling, vec![locator])),
                Some((first, locators)) if *first == spelling => locators.push(locator),
                Some(_) => break,
            }
        }
        Ok(found)
    }

    /// Everything known about dictionary `id`, for its information: the
    /// library's record, the files on disk now, and what the main file
    /// declares, read from it (from the reader already open, if any).
    ///
    /// A file that can't be opened (missing, unreadable, unsupported) isn't
    /// an error: `declared` is `None` and `unreadable` says why. `Err` means
    /// the database failed or `id` is unknown.
    pub fn details(&self, id: DictionaryId) -> Result<DictionaryDetails, LibraryError> {
        let info = self.get(id)?;
        let file = FileStamp::read(&info.path);
        let opened = match (&info.status, file) {
            (Status::Missing, _) | (_, None) => Err("file not found".to_owned()),
            _ => self.reader(id, &info.path).map_err(|e| e.to_string()),
        };
        let (description, declared, companions, unreadable) = match opened {
            Ok(dict) => {
                let metadata = dict.metadata();
                let companions = dict
                    .companion_files()
                    .into_iter()
                    .map(|path| CompanionFile {
                        size: fs::metadata(&path).ok().filter(fs::Metadata::is_file).map(|m| m.len()),
                        path,
                    })
                    .collect();
                (dict.description(), Some(metadata.details.clone()), companions, None)
            }
            Err(why) => (None, None, Vec::new(), Some(why)),
        };
        Ok(DictionaryDetails {
            info,
            file,
            description,
            declared,
            companions,
            unreadable,
        })
    }

    /// Lets dictionary `id`'s own JavaScript run in its articles, or stops it.
    /// New dictionaries start with scripts off.
    pub fn set_allow_scripts(
        &mut self,
        id: DictionaryId,
        allow: bool,
    ) -> Result<DictionaryInfo, LibraryError> {
        self.update(id, "UPDATE dictionaries SET allow_scripts = ?2 WHERE id = ?1", allow)
    }

    /// Includes dictionary `id` in search and articles, or leaves it out
    /// while keeping it in the library. New dictionaries start enabled.
    pub fn set_enabled(
        &mut self,
        id: DictionaryId,
        enabled: bool,
    ) -> Result<DictionaryInfo, LibraryError> {
        self.update(id, "UPDATE dictionaries SET enabled = ?2 WHERE id = ?1", enabled)
    }

    /// Moves dictionary `id` to `position` in the library order (0 is first;
    /// past the end means last), shifting the others, and returns the new
    /// listing. The order drives the order of article sections.
    pub fn move_dictionary(
        &mut self,
        id: DictionaryId,
        position: u32,
    ) -> Result<Vec<DictionaryInfo>, LibraryError> {
        let tx = self.db.transaction()?;
        let mut order = library_order(&tx)?;
        let from = order
            .iter()
            .position(|&d| d == id)
            .ok_or(LibraryError::UnknownDictionary(id))?;
        order.remove(from);
        order.insert((position as usize).min(order.len()), id);
        write_order(&tx, &order)?;
        tx.commit()?;
        self.dictionaries()
    }

    /// Takes dictionary `id` out of the library, with its index and settings,
    /// and returns the new listing. The file itself is left alone; adding it
    /// again starts afresh.
    pub fn remove(&mut self, id: DictionaryId) -> Result<Vec<DictionaryInfo>, LibraryError> {
        let tx = self.db.transaction()?;
        // Headwords go with it (ON DELETE CASCADE).
        if tx.execute("DELETE FROM dictionaries WHERE id = ?1", [id.0])? == 0 {
            return Err(LibraryError::UnknownDictionary(id));
        }
        write_order(&tx, &library_order(&tx)?)?;
        tx.commit()?;
        self.lock_readers().remove(&id);
        self.dictionaries()
    }

    /// Gives dictionary `id` the display name `name` (trimmed), in place of
    /// the title from its file. An empty name restores the file's title.
    /// The name is the user's: reindexing the file doesn't change it.
    pub fn rename(&mut self, id: DictionaryId, name: &str) -> Result<DictionaryInfo, LibraryError> {
        let name = Some(name.trim()).filter(|n| !n.is_empty());
        self.update(id, "UPDATE dictionaries SET user_title = ?2 WHERE id = ?1", name)
    }

    /// Records that the user looked up `headword`, as the most recent lookup.
    /// A word already in the history moves up rather than appearing twice,
    /// and only the newest [`MAX_HISTORY`] lookups are kept. An empty
    /// headword is ignored.
    pub fn record_lookup(&mut self, headword: &str) -> Result<(), LibraryError> {
        if headword.is_empty() {
            return Ok(());
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs().try_into().unwrap_or(i64::MAX));
        let tx = self.db.transaction()?;
        tx.execute("DELETE FROM history WHERE headword = ?1", [headword])?;
        tx.execute(
            "INSERT INTO history (headword, looked_up_at) VALUES (?1, ?2)",
            params![headword, now],
        )?;
        tx.execute(
            "DELETE FROM history WHERE id NOT IN
                 (SELECT id FROM history ORDER BY id DESC LIMIT ?1)",
            [to_sql_int(MAX_HISTORY)],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The words looked up, most recent first, each once: at most `limit`.
    pub fn recent_lookups(&self, limit: usize) -> Result<Vec<String>, LibraryError> {
        let mut stmt =
            self.db.prepare_cached("SELECT headword FROM history ORDER BY id DESC LIMIT ?1")?;
        let rows = stmt.query_map([to_sql_int(limit)], |row| row.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Forgets every recorded lookup.
    pub fn clear_history(&mut self) -> Result<(), LibraryError> {
        self.db.execute("DELETE FROM history", [])?;
        Ok(())
    }

    /// Runs `sql` (an `UPDATE` of row `?1` setting `?2`) on dictionary `id`.
    fn update(
        &mut self,
        id: DictionaryId,
        sql: &str,
        value: impl rusqlite::ToSql,
    ) -> Result<DictionaryInfo, LibraryError> {
        let changed = self.db.prepare_cached(sql)?.execute(params![id.0, value])?;
        if changed == 0 {
            return Err(LibraryError::UnknownDictionary(id));
        }
        self.get(id)
    }

    /// A resource of dictionary `id` (stylesheet, image, font, sound, …), as
    /// articles reference it: `path` is relative to the dictionary, with `/`
    /// or `\` separators; leading separators are ignored.
    ///
    /// The dictionary's own resource files (MDict `.mdd` volumes, in volume
    /// order) are searched first, then loose files in the dictionary's
    /// folder. A sound (a bare file name with an audio extension) found in
    /// neither then comes from an enabled, ready sound archive that has it:
    /// the one the dictionary names (DSL `#SOUND_DICTIONARY`), else the
    /// first in library order. A sound an archive has but can't decode,
    /// whether asked of the archive itself or in that fallback, is not
    /// looked for any further. `None` means not found. That includes an unknown or unusable
    /// dictionary, a resource file that can't be read, junk paths, and paths
    /// that would leave the folder (`..`, absolute paths), which are refused.
    /// Dictionaries routinely reference resources the user's copy lacks, so
    /// none of this is an error. `Err` means the database failed.
    ///
    /// Ogg Speex sounds come back decoded, as WAV, because no webview plays
    /// Speex; a Speex file that doesn't decode comes back as it is.
    pub fn resource(&self, id: DictionaryId, path: &str) -> Result<Option<Resource>, LibraryError> {
        let Some(segments) = resource::segments(path) else {
            return Ok(None);
        };
        let dict_path: Option<String> = self
            .db
            .prepare_cached("SELECT path FROM dictionaries WHERE id = ?1 AND status = 'ready'")?
            .query_row([id.0], |row| row.get(0))
            .optional()?;
        let Some(dict_path) = dict_path.map(PathBuf::from) else {
            return Ok(None);
        };
        let relative = segments.join("/");

        // A dictionary or resource file that can't be read only means this
        // resource isn't there; the article itself reports unreadable files.
        let reader = self.reader(id, &dict_path).ok();
        let bundled = match reader.as_ref().map(|dict| dict.resource(&relative)) {
            Some(Ok(bytes)) => bytes,
            // A sound archive's own sound that won't decode: it is the one
            // the link means, so nothing else answers for it.
            Some(Err(_)) if format::is_sound_archive(&dict_path) => return Ok(None),
            _ => None,
        };
        let bytes = bundled.or_else(|| {
            let folder = dict_path.parent()?;
            fs::read(resource::loose_file(folder, &segments)?).ok()
        });
        let bytes = match bytes {
            Some(bytes) => Some(bytes),
            None => {
                let named = reader.as_ref().and_then(|dict| dict.sound_archive());
                self.archived_sound(id, named, &segments)?
            }
        };
        Ok(bytes.map(|bytes| resource::playable(&relative, bytes)))
    }

    /// The sound `segments` names, from the enabled, ready sound archives
    /// (other than dictionary `id`) that have it: first the one whose file
    /// name without extension is `named`, in any letter case, then the
    /// others in library order. The first that has it answers, so a sound
    /// it can't decode is `None`. Only a bare file name with an audio
    /// extension is looked for. The archives' headwords are their sound
    /// names, so the index picks the candidates and no archive without the
    /// sound is opened.
    fn archived_sound(&self, id: DictionaryId, named: Option<&str>, segments: &[&str]) -> Result<Option<Vec<u8>>, LibraryError> {
        let [name] = segments else {
            return Ok(None);
        };
        let stem = format::without_audio_extension(name);
        if stem.len() == name.len() {
            return Ok(None);
        }
        let candidates: Vec<(i64, String)> = self
            .db
            .prepare_cached(
                "SELECT d.id, d.path FROM dictionaries d
                 WHERE d.enabled AND d.status = 'ready' AND d.id <> ?2
                   AND EXISTS (SELECT 1 FROM headwords h WHERE h.folded = ?1 AND h.dictionary_id = d.id)
                 ORDER BY d.position",
            )?
            .query_map(rusqlite::params![fold(stem), id.0], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        let mut candidates: Vec<(DictionaryId, PathBuf)> = candidates
            .into_iter()
            .map(|(archive, path)| (DictionaryId(archive), PathBuf::from(path)))
            .filter(|(_, path)| format::is_sound_archive(path))
            .collect();
        if let Some(named) = named.map(str::to_lowercase) {
            let is_named = |path: &Path| {
                let stem = path.file_stem().and_then(|stem| stem.to_str());
                stem.is_some_and(|stem| stem.to_lowercase() == named)
            };
            // Stable, so the others keep their library order.
            candidates.sort_by_key(|(_, path)| !is_named(path));
        }
        // The first archive that has the sound answers, even if it won't
        // decode; one that can't be opened has none.
        for (archive, path) in candidates {
            let Ok(dict) = self.reader(archive, &path) else {
                continue;
            };
            match dict.resource(name) {
                Ok(Some(bytes)) => return Ok(Some(bytes)),
                Ok(None) => {}
                Err(_) => return Ok(None),
            }
        }
        Ok(None)
    }

    /// The icon of dictionary `id`: the picture file found beside it when it
    /// was last indexed, read now. `None` if it has none (or the file is gone
    /// or unreadable since), or `id` is unknown. `Err` means the database
    /// failed.
    pub fn icon(&self, id: DictionaryId) -> Result<Option<Resource>, LibraryError> {
        let path: Option<String> = self
            .db
            .prepare_cached("SELECT icon_path FROM dictionaries WHERE id = ?1")?
            .query_row([id.0], |row| row.get(0))
            .optional()?
            .flatten();
        Ok(path.and_then(|path| {
            let bytes = fs::read(&path).ok()?;
            Some(Resource { bytes, content_type: resource::content_type(&path) })
        }))
    }

    /// The open reader for dictionary `id`, opening `path` if needed.
    fn reader(&self, id: DictionaryId, path: &Path) -> Result<Arc<dyn Dictionary>, FormatError> {
        if let Some(dict) = self.lock_readers().get(&id) {
            return Ok(Arc::clone(dict));
        }
        // Open without holding the lock; a racing opener's copy is equal.
        let dict: Arc<dyn Dictionary> = Arc::from(format::open(path)?);
        Ok(Arc::clone(self.lock_readers().entry(id).or_insert(dict)))
    }

    fn lock_readers(&self) -> ReadersGuard<'_> {
        lock_readers(&self.readers)
    }

    fn get(&self, id: DictionaryId) -> Result<DictionaryInfo, LibraryError> {
        let mut stmt = self.db.prepare_cached(&format!("{SELECT_INFO} WHERE d.id = ?1"))?;
        stmt.query_row([id.0], DictionaryInfo::from_row)
            .optional()?
            .ok_or(LibraryError::UnknownDictionary(id))
    }

    fn find_by_path(&self, path: &str) -> Result<Option<DictionaryInfo>, LibraryError> {
        let mut stmt = self
            .db
            .prepare_cached(&format!("{SELECT_INFO} WHERE d.path = ?1"))?;
        Ok(stmt.query_row([path], DictionaryInfo::from_row).optional()?)
    }

}

type ReadersGuard<'a> = std::sync::MutexGuard<'a, HashMap<DictionaryId, Arc<dyn Dictionary>>>;

fn lock_readers(readers: &Readers) -> ReadersGuard<'_> {
    // The map stays consistent even if a holder panicked.
    readers.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Opens a connection to the library database at `path`.
fn connect(path: &Path) -> Result<Connection, LibraryError> {
    let db = Connection::open(path)?;
    db.execute_batch(
        "PRAGMA foreign_keys = ON;
         PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;",
    )?;
    // The library and its indexer write through separate connections; each
    // waits out the other's short transactions.
    db.busy_timeout(Duration::from_secs(30))?;
    Ok(db)
}

/// The one spelling of `path` the library stores: canonical (`.` and `..`
/// resolved, links followed, the on-disk letter case on Windows) when the
/// file exists, so the same file is never added twice; otherwise just made
/// absolute.
fn normalize(path: &Path) -> Result<PathBuf, LibraryError> {
    match dunce::canonicalize(path) {
        Ok(path) => Ok(path),
        Err(_) => Ok(std::path::absolute(path)?),
    }
}

fn path_text(path: &Path) -> Result<&str, LibraryError> {
    path.to_str().ok_or_else(|| LibraryError::PathNotUnicode(path.to_owned()))
}

fn folder_error(path: &Path, error: io::Error) -> LibraryError {
    LibraryError::Folder(path.to_owned(), error)
}

/// Every dictionary file under `folder`, recursively, sorted by path.
///
/// A dictionary file is whatever [`format::is_dictionary_file`] accepts, less
/// [`format::without_uncompressed_copies`]; companion files such as `.mdd`
/// volumes are found from them. Linked subfolders are not followed, so a
/// link loop can't trap the scan. Subfolders that can't be read are skipped;
/// `folder` itself must be readable.
fn find_dictionary_files(folder: &Path) -> Result<Vec<PathBuf>, LibraryError> {
    let mut found = Vec::new();
    let mut pending = vec![folder.to_owned()];
    while let Some(dir) = pending.pop() {
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) if dir == folder => return Err(folder_error(folder, error)),
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else { continue };
            let path = entry.path();
            if kind.is_dir() {
                pending.push(path);
            } else if format::is_dictionary_file(&path) && path.is_file() {
                found.push(path);
            }
        }
    }
    found.sort();
    Ok(format::without_uncompressed_copies(found))
}

/// Every dictionary id, in library order.
fn library_order(tx: &Transaction<'_>) -> Result<Vec<DictionaryId>, LibraryError> {
    let mut stmt = tx.prepare_cached("SELECT id FROM dictionaries ORDER BY position, id")?;
    let ids = stmt.query_map([], |row| row.get(0).map(DictionaryId))?;
    Ok(ids.collect::<Result<_, _>>()?)
}

/// Numbers the dictionaries `0, 1, …` in the order of `ids`.
fn write_order(tx: &Transaction<'_>, ids: &[DictionaryId]) -> Result<(), LibraryError> {
    let mut stmt = tx.prepare_cached("UPDATE dictionaries SET position = ?2 WHERE id = ?1")?;
    for (position, id) in ids.iter().enumerate() {
        stmt.execute(params![id.0, to_sql_int(position)])?;
    }
    Ok(())
}

/// SQL condition: headword row `h` belongs to a searchable dictionary.
///
/// The unary `+` stops SQLite from driving the query by the
/// `headwords_by_dictionary` index (a full scan plus sort); search must
/// walk the `folded` range of `headwords_by_folded` instead.
const SEARCHABLE: &str =
    "+h.dictionary_id IN (SELECT id FROM dictionaries WHERE enabled AND status = 'ready')";

fn to_sql_int(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

/// What the library has for one headword: see [`Library::article`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Article {
    /// One per dictionary that has the headword, in library order.
    pub sections: Vec<ArticleSection>,
    /// The other spellings of the headword that differ only in case or
    /// diacritics ("see also"), in search order.
    pub see_also: Vec<String>,
}

/// The `ORDER BY` terms putting headwords `h` in [`EntryLocator`] order. A
/// locator is a `u64` stored bit for bit as SQLite's signed integer, so
/// those with the top bit set (negative there) go last.
const LOCATOR_ORDER: &str = "h.locator < 0, h.locator";

/// How many redirects in a row an article follows before giving up (the
/// loop guard).
const MAX_REDIRECTS: usize = 5;

/// One dictionary's entries for an article, as [`Library::follow`]
/// gathers them.
#[derive(Default)]
struct Resolved {
    entries: Vec<String>,
    /// Where the entries came from, to show each only once.
    seen: Vec<EntryLocator>,
    /// The final target of the first redirect followed.
    redirect: Option<String>,
    /// Whether some entry is the headword's own, reached without a redirect.
    own_entry: bool,
    /// Why the first broken redirect was left out.
    broken: Option<String>,
}

/// Why [`Library::follow`] stopped.
enum Unresolved {
    /// The dictionary file couldn't be read.
    Read(FormatError),
    /// The library database failed.
    Library(LibraryError),
}

impl From<LibraryError> for Unresolved {
    fn from(e: LibraryError) -> Self {
        Self::Library(e)
    }
}

/// One dictionary's part of an [`Article`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArticleSection {
    pub dictionary_id: DictionaryId,
    pub dictionary_title: String,
    /// Whether the dictionary's JavaScript may run: see
    /// [`Library::set_allow_scripts`].
    pub allow_scripts: bool,
    /// The headword whose entries are shown, when the one looked up
    /// redirects there (`went` → `go`): the final target, after every hop.
    /// `None` when the entries (or some of them) are the headword's own.
    pub redirect: Option<String>,
    /// The raw HTML of each entry, in file order, or why the dictionary
    /// could not be read (e.g. its file has gone) or its entries are all
    /// broken redirects.
    pub entries: Result<Vec<String>, String>,
}

/// What a hover lookup shows: see [`Library::hover_article`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoverArticle {
    /// The headword found, in the dictionary's spelling.
    pub headword: String,
    /// Whether the dictionary has an icon (see [`Library::icon`]).
    pub has_icon: bool,
    /// The dictionary's section, its entries always readable.
    pub section: ArticleSection,
}

/// A dictionary resource: see [`Library::resource`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resource {
    pub bytes: Vec<u8>,
    /// MIME type, from the file extension (`application/octet-stream` if
    /// unknown), or `audio/wav` for Speex decoded to WAV.
    pub content_type: &'static str,
}

/// One page of [`Library::search`] results.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchPage {
    /// Headwords on this page, in result order.
    pub items: Vec<String>,
    /// Number of matching headwords across all pages.
    pub total_count: u64,
    /// "Did you mean": when nothing matches, headwords a few typing
    /// mistakes from the query, closest first (at most [`MAX_SUGGESTIONS`]).
    /// Empty whenever something matches.
    pub suggestions: Vec<String>,
}

/// The most "did you mean" suggestions a search offers.
pub const MAX_SUGGESTIONS: usize = 8;

/// The most lookups the history keeps; older ones are forgotten.
pub const MAX_HISTORY: usize = 1000;

/// The most headword spellings a search scans for suggestions.
const SUGGESTION_CANDIDATES: usize = 2000;

const SELECT_INFO: &str = "
    SELECT d.id, d.path, COALESCE(d.user_title, d.title), d.title, d.position, d.enabled,
           d.file_size, d.file_mtime_ns, d.status, d.error, d.allow_scripts,
           CASE WHEN d.status = 'ready'
                THEN (SELECT COUNT(*) FROM headwords h WHERE h.dictionary_id = d.id)
                ELSE 0 END,
           d.icon_path IS NOT NULL
    FROM dictionaries d";

/// Identifies a dictionary within one library.
///
/// Once a dictionary is removed, a later one may get its id. Callers holding
/// ids (open articles, `dict://` URLs) refetch after every library change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DictionaryId(i64);

impl DictionaryId {
    /// The id for a number previously produced by [`DictionaryId::to_raw`]
    /// (e.g. received back from the frontend). An unknown number is not an
    /// error: lookups treat it as a dictionary that isn't there.
    pub const fn from_raw(raw: i64) -> Self {
        Self(raw)
    }

    /// The number to hand to the frontend (and to `dict://` URLs).
    pub const fn to_raw(self) -> i64 {
        self.0
    }
}

impl fmt::Display for DictionaryId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Identifies a remembered folder within one library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FolderId(i64);

impl FolderId {
    /// The id for a number previously produced by [`FolderId::to_raw`].
    pub const fn from_raw(raw: i64) -> Self {
        Self(raw)
    }

    /// The number to hand to the frontend.
    pub const fn to_raw(self) -> i64 {
        self.0
    }
}

impl fmt::Display for FolderId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// A folder the user added: see [`Library::add_folder`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderInfo {
    pub id: FolderId,
    /// Canonical absolute path of the folder.
    pub path: PathBuf,
}

/// What adding or rescanning a folder did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderScan {
    pub folder: FolderInfo,
    /// The dictionaries this scan added to the library, in path order,
    /// unusable ones (with [`Status::Error`]) included. Files that were
    /// already in the library are not listed.
    pub added: Vec<DictionaryInfo>,
}

/// A dictionary as the library lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DictionaryInfo {
    pub id: DictionaryId,
    /// Absolute path of the dictionary file.
    pub path: PathBuf,
    /// Display name: the user's rename, else [`file_title`](Self::file_title).
    pub title: String,
    /// The title read from the file (HTML stripped, falling back to the
    /// file name).
    pub file_title: String,
    /// Place in the library order (0 is first).
    pub position: u32,
    pub enabled: bool,
    /// Size and modification time of the file when it was last indexed, or
    /// `None` if it hasn't been yet or the file could not be read.
    pub file: Option<FileStamp>,
    pub status: Status,
    /// Whether the dictionary's own JavaScript may run in its articles
    /// (off for new dictionaries).
    pub allow_scripts: bool,
    /// Number of indexed headwords (0 unless [`Status::Ready`]).
    pub headword_count: u64,
    /// Whether an icon was found for it when it was last indexed (see
    /// [`Library::icon`]).
    pub has_icon: bool,
}

impl DictionaryInfo {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let size: Option<i64> = row.get(6)?;
        let mtime_ns: Option<i64> = row.get(7)?;
        let status: String = row.get(8)?;
        let error: Option<String> = row.get(9)?;
        Ok(Self {
            id: DictionaryId(row.get(0)?),
            path: PathBuf::from(row.get::<_, String>(1)?),
            title: row.get(2)?,
            file_title: row.get(3)?,
            position: row.get(4)?,
            enabled: row.get(5)?,
            file: size.zip(mtime_ns).map(|(size, ns)| FileStamp {
                size: size as u64,
                modified: UNIX_EPOCH + Duration::from_nanos(ns as u64),
            }),
            status: match status.as_str() {
                "ready" => Status::Ready,
                "indexing" => Status::Indexing,
                "needs_reindex" => Status::NeedsReindex,
                "missing" => Status::Missing,
                _ => Status::Error(error.unwrap_or(status)),
            },
            allow_scripts: row.get(10)?,
            headword_count: row.get::<_, i64>(11)? as u64,
            has_icon: row.get(12)?,
        })
    }
}

/// Everything known about one dictionary: see [`Library::details`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DictionaryDetails {
    pub info: DictionaryInfo,
    /// The main file's size and modification time now (`None` if it can't
    /// be read).
    pub file: Option<FileStamp>,
    /// The description the file gives (may contain HTML).
    pub description: Option<String>,
    /// What the file declares about itself (`None` if it couldn't be opened).
    pub declared: Option<FileDetails>,
    /// The other files the dictionary reads (MDict `.mdd` volumes, DSL companion files), in the
    /// order it reads them.
    pub companions: Vec<CompanionFile>,
    /// Why the file couldn't be opened, if it couldn't.
    pub unreadable: Option<String>,
}

/// A file a dictionary reads besides its main one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompanionFile {
    pub path: PathBuf,
    /// Its size now (`None` if it can't be read, or is a folder).
    pub size: Option<u64>,
}

/// Where a dictionary stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Waiting to be indexed or being indexed, and not searchable yet. The
    /// [`Indexer`] reports progress.
    Indexing,
    /// Indexed and searchable.
    Ready,
    /// Indexing was cancelled or interrupted, and nothing of it was kept.
    /// See [`Library::reindex`].
    NeedsReindex,
    /// The file was gone at the last [`Library::check_files`]. Not
    /// searchable; see [`Library::relocate`].
    Missing,
    /// Could not be opened or indexed; the message says why
    /// (e.g. `"unsupported: needs registration key"`).
    Error(String),
}

/// A file's size and modification time, used to notice changes on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStamp {
    pub size: u64,
    pub modified: SystemTime,
}

impl FileStamp {
    fn read(path: &Path) -> Option<Self> {
        let meta = fs::metadata(path).ok()?;
        Some(Self {
            size: meta.len(),
            modified: meta.modified().ok()?,
        })
    }

    /// Nanoseconds since the Unix epoch (0 for earlier times).
    fn modified_ns(self) -> i64 {
        self.modified
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_nanos()).unwrap_or(i64::MAX))
    }
}

/// The library itself failed (as opposed to one dictionary in it).
#[derive(Debug)]
pub enum LibraryError {
    /// The database could not be read or written.
    Database(rusqlite::Error),
    /// A filesystem operation failed.
    Io(io::Error),
    /// The database was written by a newer version of the app.
    NewerSchema(i64),
    /// The path cannot be stored because it is not valid Unicode.
    PathNotUnicode(PathBuf),
    /// No dictionary in the library has this id.
    UnknownDictionary(DictionaryId),
    /// The library remembers no folder with this id.
    UnknownFolder(FolderId),
    /// A folder to add or rescan could not be read (missing, not a folder,
    /// no permission).
    Folder(PathBuf, io::Error),
    /// The file is already in the library, as the dictionary with this
    /// display name.
    AlreadyInLibrary(PathBuf, String),
}

impl fmt::Display for LibraryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Database(e) => write!(f, "library database error: {e}"),
            Self::Io(e) => write!(f, "library file error: {e}"),
            Self::NewerSchema(v) => write!(
                f,
                "the library was created by a newer version of the app (schema {v})"
            ),
            Self::PathNotUnicode(p) => {
                write!(f, "unsupported file path (not valid Unicode): {}", p.display())
            }
            Self::UnknownDictionary(id) => write!(f, "no dictionary with id {id} in the library"),
            Self::UnknownFolder(id) => write!(f, "no folder with id {id} in the library"),
            Self::Folder(p, e) => write!(f, "cannot read folder {}: {e}", p.display()),
            Self::AlreadyInLibrary(p, title) => {
                write!(f, "{} is already in the library as \"{title}\"", p.display())
            }
        }
    }
}

impl std::error::Error for LibraryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Database(e) => Some(e),
            Self::Io(e) | Self::Folder(_, e) => Some(e),
            _ => None,
        }
    }
}

impl From<rusqlite::Error> for LibraryError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Database(e)
    }
}

impl From<io::Error> for LibraryError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}
