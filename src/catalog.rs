#![allow(dead_code)]

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
};

use rusqlite::{Connection, OptionalExtension, params};
use rusqlite_migration::{M, Migrations};
use thiserror::Error;
use uuid::Uuid;

use crate::edits::EditRecipe;

const CATALOG_FILE: &str = "catalog.sqlite3";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PhotoId(pub Uuid);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AlbumId(pub Uuid);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumRecord {
    pub id: AlbumId,
    pub name: String,
    /// Membership order is independent from the photo's folder or capture date.
    pub photo_ids: Vec<PhotoId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(i64)]
pub enum ThumbnailStatus {
    #[default]
    Missing = 0,
    Pending = 1,
    Ready = 2,
    Failed = 3,
}

impl ThumbnailStatus {
    fn from_database(value: i64) -> Self {
        match value {
            1 => Self::Pending,
            2 => Self::Ready,
            3 => Self::Failed,
            _ => Self::Missing,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PhotoRecord {
    pub id: PhotoId,
    pub root_id: i64,
    pub path: PathBuf,
    pub file_size: u64,
    pub modified_ns: i64,
    pub width: u32,
    pub height: u32,
    pub capture_date: Option<i64>,
    pub orientation: Option<u16>,
    pub gps_latitude: Option<f64>,
    pub gps_longitude: Option<f64>,
    /// Reserved for an explicit, future duplicate-analysis pass.
    pub content_hash: Option<String>,
    pub thumbnail_status: ThumbnailStatus,
    pub indexed_at: i64,
    pub curation: PhotoCuration,
    /// Versioned instructions; the original file remains untouched.
    pub edit_recipe: EditRecipe,
}

/// Lightweight, non-destructive organization stored alongside a catalog row.
///
/// This intentionally stays separate from future album membership and edit
/// recipes so those features can evolve without changing the primary photo
/// identity.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PhotoCuration {
    pub starred: bool,
    pub hidden: bool,
    pub caption: Option<String>,
}

#[derive(Debug, Clone)]
pub struct WatchedRoot {
    pub id: i64,
    pub path: PathBuf,
}

#[derive(Debug, Clone, Default)]
pub struct CatalogSnapshot {
    pub roots: Vec<WatchedRoot>,
    pub photos: Vec<PhotoRecord>,
    pub albums: Vec<AlbumRecord>,
}

#[derive(Debug, Clone)]
pub struct DiscoveredFile {
    pub path: PathBuf,
    pub file_size: u64,
    pub modified_ns: i64,
    pub width: u32,
    pub height: u32,
    pub capture_date: Option<i64>,
    pub orientation: Option<u16>,
    pub gps_latitude: Option<f64>,
    pub gps_longitude: Option<f64>,
}

/// Size + mtime stamp used to detect unchanged files without reading them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStamp {
    pub file_size: u64,
    pub modified_ns: i64,
}

#[derive(Debug)]
pub enum CatalogCommand {
    LoadSnapshot,
    AddRoot(PathBuf),
    RemoveRoot(PathBuf),
    ReconcileBatch {
        root: PathBuf,
        scan_id: i64,
        files: Vec<DiscoveredFile>,
    },
    /// Loads the (path → size/mtime) index for a root so scans can skip
    /// probing files that have not changed.
    LoadRootFileIndex {
        root: PathBuf,
    },
    /// Stamps unchanged files as seen by `scan_id` without touching their
    /// probed metadata.
    MarkSeenBatch {
        root: PathBuf,
        scan_id: i64,
        paths: Vec<PathBuf>,
    },
    FinishReconcile {
        root: PathBuf,
        scan_id: i64,
    },
    SetStarred {
        photo_id: PhotoId,
        starred: bool,
    },
    SetHidden {
        photo_id: PhotoId,
        hidden: bool,
    },
    SetCaption {
        photo_id: PhotoId,
        caption: Option<String>,
    },
    SetEditRecipe {
        photo_id: PhotoId,
        recipe: EditRecipe,
    },
    RevertEditRecipe {
        photo_id: PhotoId,
    },
    CreateAlbum {
        name: String,
    },
    RenameAlbum {
        album_id: AlbumId,
        name: String,
    },
    DeleteAlbum {
        album_id: AlbumId,
    },
    ReorderAlbums {
        album_ids: Vec<AlbumId>,
    },
    AddPhotosToAlbum {
        album_id: AlbumId,
        photo_ids: Vec<PhotoId>,
    },
    RemovePhotosFromAlbum {
        album_id: AlbumId,
        photo_ids: Vec<PhotoId>,
    },
}

#[derive(Debug)]
pub enum CatalogEvent {
    SnapshotLoaded(CatalogSnapshot),
    RootAdded(WatchedRoot),
    RootRemoved(PathBuf),
    BatchReconciled {
        upserted: usize,
    },
    RootFileIndex(HashMap<PathBuf, FileStamp>),
    BatchMarkedSeen {
        seen: usize,
    },
    ReconcileFinished {
        removed: usize,
    },
    CurationUpdated {
        photo_id: PhotoId,
        curation: PhotoCuration,
    },
    EditRecipeUpdated {
        photo_id: PhotoId,
        recipe: EditRecipe,
    },
    AlbumCreated(AlbumRecord),
    AlbumRenamed(AlbumRecord),
    AlbumDeleted(AlbumId),
    AlbumsReordered,
    AlbumMembershipUpdated(AlbumRecord),
}

#[derive(Debug, Error)]
pub enum CatalogError {
    #[error("catalog database error: {0}")]
    Database(String),
    #[error("catalog migration failed: {0}")]
    Migration(String),
    #[error("catalog worker is unavailable")]
    WorkerUnavailable,
    #[error("catalog root is not registered: {0}")]
    UnknownRoot(PathBuf),
    #[error("catalog path has no parent: {0}")]
    MissingParent(PathBuf),
    #[error("album name cannot be empty")]
    EmptyAlbumName,
    #[error("album does not exist: {0:?}")]
    UnknownAlbum(AlbumId),
}

impl From<rusqlite::Error> for CatalogError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Database(error.to_string())
    }
}

pub trait Catalog: Send + 'static {
    fn execute(&mut self, command: CatalogCommand) -> Result<CatalogEvent, CatalogError>;
}

struct WorkerRequest {
    command: CatalogCommand,
    reply: mpsc::Sender<Result<CatalogEvent, CatalogError>>,
}

/// Cloneable front-end to the application's single SQLite connection.
#[derive(Debug, Clone)]
pub struct CatalogWorker {
    sender: mpsc::Sender<WorkerRequest>,
}

impl CatalogWorker {
    pub fn open(data_dir: &Path) -> Result<Self, CatalogError> {
        fs::create_dir_all(data_dir).map_err(|error| CatalogError::Database(error.to_string()))?;
        Self::open_path(data_dir.join(CATALOG_FILE))
    }

    pub fn open_path(path: PathBuf) -> Result<Self, CatalogError> {
        if path.parent().is_none() {
            return Err(CatalogError::MissingParent(path));
        }

        let (sender, receiver) = mpsc::channel::<WorkerRequest>();
        let (ready_sender, ready_receiver) = mpsc::sync_channel(1);

        thread::Builder::new()
            .name("catalog-db".to_owned())
            .spawn(move || {
                let mut catalog = match SqliteCatalog::open(&path) {
                    Ok(catalog) => {
                        let _ = ready_sender.send(Ok(()));
                        catalog
                    }
                    Err(error) => {
                        let _ = ready_sender.send(Err(error));
                        return;
                    }
                };

                while let Ok(request) = receiver.recv() {
                    let result = catalog.execute(request.command);
                    let _ = request.reply.send(result);
                }
            })
            .map_err(|_| CatalogError::WorkerUnavailable)?;

        ready_receiver
            .recv()
            .map_err(|_| CatalogError::WorkerUnavailable)??;

        Ok(Self { sender })
    }

    pub fn execute(&self, command: CatalogCommand) -> Result<CatalogEvent, CatalogError> {
        let (reply, receiver) = mpsc::channel();
        self.sender
            .send(WorkerRequest { command, reply })
            .map_err(|_| CatalogError::WorkerUnavailable)?;
        receiver
            .recv()
            .map_err(|_| CatalogError::WorkerUnavailable)?
    }
}

struct SqliteCatalog {
    connection: Connection,
}

impl SqliteCatalog {
    fn open(path: &Path) -> Result<Self, CatalogError> {
        let mut connection = Connection::open(path)?;
        connection.pragma_update(None, "foreign_keys", "ON")?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "NORMAL")?;

        migrations()
            .to_latest(&mut connection)
            .map_err(|error| CatalogError::Migration(error.to_string()))?;

        Ok(Self { connection })
    }

    fn load_snapshot(&self) -> Result<CatalogSnapshot, CatalogError> {
        let roots = {
            let mut statement = self
                .connection
                .prepare("SELECT id, path_key FROM watched_roots ORDER BY path_display")?;
            statement
                .query_map([], |row| {
                    Ok(WatchedRoot {
                        id: row.get(0)?,
                        path: bytes_to_path(row.get::<_, Vec<u8>>(1)?),
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?
        };

        let photos = {
            let mut statement = self.connection.prepare(
                "SELECT id, root_id, path_key, file_size, modified_ns, width, height,
                        capture_date, orientation, gps_latitude, gps_longitude,
                        content_hash, thumbnail_status, indexed_at, starred, hidden, caption,
                        edit_recipes.recipe_json
                 FROM photos
                 LEFT JOIN edit_recipes ON edit_recipes.photo_id = photos.id
                 ORDER BY COALESCE(capture_date, modified_ns) DESC, path_display",
            )?;
            statement
                .query_map([], |row| {
                    let id = row.get::<_, String>(0)?;
                    let uuid = Uuid::parse_str(&id).map_err(|error| {
                        rusqlite::Error::FromSqlConversionFailure(
                            id.len(),
                            rusqlite::types::Type::Text,
                            Box::new(error),
                        )
                    })?;
                    Ok(PhotoRecord {
                        id: PhotoId(uuid),
                        root_id: row.get(1)?,
                        path: bytes_to_path(row.get::<_, Vec<u8>>(2)?),
                        file_size: row.get::<_, i64>(3)?.max(0) as u64,
                        modified_ns: row.get(4)?,
                        width: row.get::<_, i64>(5)?.max(0) as u32,
                        height: row.get::<_, i64>(6)?.max(0) as u32,
                        capture_date: row.get(7)?,
                        orientation: row.get::<_, Option<i64>>(8)?.map(|value| value as u16),
                        gps_latitude: row.get(9)?,
                        gps_longitude: row.get(10)?,
                        content_hash: row.get(11)?,
                        thumbnail_status: ThumbnailStatus::from_database(row.get(12)?),
                        indexed_at: row.get(13)?,
                        curation: PhotoCuration {
                            starred: row.get(14)?,
                            hidden: row.get(15)?,
                            caption: row.get(16)?,
                        },
                        edit_recipe: row
                            .get::<_, Option<String>>(17)?
                            .map(|json| {
                                serde_json::from_str(&json).map_err(|error| {
                                    rusqlite::Error::FromSqlConversionFailure(
                                        json.len(),
                                        rusqlite::types::Type::Text,
                                        Box::new(error),
                                    )
                                })
                            })
                            .transpose()?
                            .unwrap_or_default(),
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?
        };

        let albums = self.load_albums()?;

        Ok(CatalogSnapshot {
            roots,
            photos,
            albums,
        })
    }

    fn load_albums(&self) -> Result<Vec<AlbumRecord>, CatalogError> {
        let mut statement = self
            .connection
            .prepare("SELECT id, name FROM albums ORDER BY sort_order, created_at, id")?;
        let rows = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;

        rows.into_iter()
            .map(|(id, name)| {
                let album_id = AlbumId(parse_uuid(&id)?);
                let mut membership = self.connection.prepare(
                    "SELECT photo_id FROM album_photos
                     WHERE album_id = ?1 ORDER BY sort_order, added_at, photo_id",
                )?;
                let photo_ids = membership
                    .query_map(params![id], |row| {
                        let id = row.get::<_, String>(0)?;
                        Ok(PhotoId(parse_uuid(&id)?))
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(AlbumRecord {
                    id: album_id,
                    name,
                    photo_ids,
                })
            })
            .collect()
    }

    fn add_root(&self, path: PathBuf) -> Result<WatchedRoot, CatalogError> {
        let key = path_to_bytes(&path);
        self.connection.execute(
            "INSERT INTO watched_roots (path_key, path_display) VALUES (?1, ?2)
             ON CONFLICT(path_key) DO UPDATE SET path_display = excluded.path_display",
            params![key, path.to_string_lossy()],
        )?;

        let id = self.connection.query_row(
            "SELECT id FROM watched_roots WHERE path_key = ?1",
            params![path_to_bytes(&path)],
            |row| row.get(0),
        )?;
        Ok(WatchedRoot { id, path })
    }

    fn remove_root(&self, path: PathBuf) -> Result<CatalogEvent, CatalogError> {
        self.connection.execute(
            "DELETE FROM watched_roots WHERE path_key = ?1",
            params![path_to_bytes(&path)],
        )?;
        Ok(CatalogEvent::RootRemoved(path))
    }

    fn root_id(&self, root: &Path) -> Result<i64, CatalogError> {
        self.connection
            .query_row(
                "SELECT id FROM watched_roots WHERE path_key = ?1",
                params![path_to_bytes(root)],
                |row| row.get(0),
            )
            .optional()?
            .ok_or_else(|| CatalogError::UnknownRoot(root.to_owned()))
    }

    fn reconcile_batch(
        &mut self,
        root: PathBuf,
        scan_id: i64,
        files: Vec<DiscoveredFile>,
    ) -> Result<CatalogEvent, CatalogError> {
        let root_id = self.root_id(&root)?;
        let transaction = self.connection.transaction()?;
        {
            let mut statement = transaction.prepare_cached(
                "INSERT INTO photos (
                    id, root_id, path_key, path_display, file_size, modified_ns,
                    width, height, capture_date, orientation, gps_latitude,
                    gps_longitude, last_seen_scan
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
                 ON CONFLICT(root_id, path_key) DO UPDATE SET
                    path_display = excluded.path_display,
                    file_size = excluded.file_size,
                    modified_ns = excluded.modified_ns,
                    last_seen_scan = excluded.last_seen_scan,
                    width = excluded.width,
                    height = excluded.height,
                    capture_date = excluded.capture_date,
                    orientation = excluded.orientation,
                    gps_latitude = excluded.gps_latitude,
                    gps_longitude = excluded.gps_longitude,
                    content_hash = CASE
                        WHEN photos.file_size != excluded.file_size
                          OR photos.modified_ns != excluded.modified_ns
                        THEN NULL ELSE photos.content_hash END,
                    thumbnail_status = CASE
                        WHEN photos.file_size != excluded.file_size
                          OR photos.modified_ns != excluded.modified_ns
                        THEN 0 ELSE photos.thumbnail_status END",
            )?;
            for file in &files {
                statement.execute(params![
                    Uuid::new_v4().to_string(),
                    root_id,
                    path_to_bytes(&file.path),
                    file.path.to_string_lossy(),
                    file.file_size.min(i64::MAX as u64) as i64,
                    file.modified_ns,
                    file.width,
                    file.height,
                    file.capture_date,
                    file.orientation,
                    file.gps_latitude,
                    file.gps_longitude,
                    scan_id,
                ])?;
            }
        }
        transaction.commit()?;
        Ok(CatalogEvent::BatchReconciled {
            upserted: files.len(),
        })
    }

    fn load_root_file_index(&self, root: PathBuf) -> Result<CatalogEvent, CatalogError> {
        let root_id = self.root_id(&root)?;
        let mut statement = self.connection.prepare_cached(
            "SELECT path_key, file_size, modified_ns FROM photos WHERE root_id = ?1",
        )?;
        let index = statement
            .query_map(params![root_id], |row| {
                Ok((
                    bytes_to_path(row.get::<_, Vec<u8>>(0)?),
                    FileStamp {
                        file_size: row.get::<_, i64>(1)?.max(0) as u64,
                        modified_ns: row.get(2)?,
                    },
                ))
            })?
            .collect::<Result<HashMap<_, _>, _>>()?;
        Ok(CatalogEvent::RootFileIndex(index))
    }

    fn mark_seen_batch(
        &mut self,
        root: PathBuf,
        scan_id: i64,
        paths: Vec<PathBuf>,
    ) -> Result<CatalogEvent, CatalogError> {
        let root_id = self.root_id(&root)?;
        let transaction = self.connection.transaction()?;
        {
            let mut statement = transaction.prepare_cached(
                "UPDATE photos SET last_seen_scan = ?3 WHERE root_id = ?1 AND path_key = ?2",
            )?;
            for path in &paths {
                statement.execute(params![root_id, path_to_bytes(path), scan_id])?;
            }
        }
        transaction.commit()?;
        Ok(CatalogEvent::BatchMarkedSeen { seen: paths.len() })
    }

    fn finish_reconcile(&self, root: PathBuf, scan_id: i64) -> Result<CatalogEvent, CatalogError> {
        let root_id = self.root_id(&root)?;
        let removed = self.connection.execute(
            "DELETE FROM photos WHERE root_id = ?1 AND last_seen_scan != ?2",
            params![root_id, scan_id],
        )?;
        Ok(CatalogEvent::ReconcileFinished { removed })
    }

    fn set_starred(&self, photo_id: PhotoId, starred: bool) -> Result<CatalogEvent, CatalogError> {
        self.connection.execute(
            "UPDATE photos SET starred = ?2 WHERE id = ?1",
            params![photo_id.0.to_string(), starred],
        )?;
        self.curation_event(photo_id)
    }

    fn set_hidden(&self, photo_id: PhotoId, hidden: bool) -> Result<CatalogEvent, CatalogError> {
        self.connection.execute(
            "UPDATE photos SET hidden = ?2 WHERE id = ?1",
            params![photo_id.0.to_string(), hidden],
        )?;
        self.curation_event(photo_id)
    }

    fn set_caption(
        &self,
        photo_id: PhotoId,
        caption: Option<String>,
    ) -> Result<CatalogEvent, CatalogError> {
        let caption = caption.and_then(|value| {
            let trimmed = value.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        });
        self.connection.execute(
            "UPDATE photos SET caption = ?2 WHERE id = ?1",
            params![photo_id.0.to_string(), caption],
        )?;
        self.curation_event(photo_id)
    }

    fn curation_event(&self, photo_id: PhotoId) -> Result<CatalogEvent, CatalogError> {
        let curation = self.connection.query_row(
            "SELECT starred, hidden, caption FROM photos WHERE id = ?1",
            params![photo_id.0.to_string()],
            |row| {
                Ok(PhotoCuration {
                    starred: row.get(0)?,
                    hidden: row.get(1)?,
                    caption: row.get(2)?,
                })
            },
        )?;
        Ok(CatalogEvent::CurationUpdated { photo_id, curation })
    }

    fn set_edit_recipe(
        &self,
        photo_id: PhotoId,
        recipe: EditRecipe,
    ) -> Result<CatalogEvent, CatalogError> {
        let recipe = recipe.normalized();
        let json = serde_json::to_string(&recipe)
            .map_err(|error| CatalogError::Database(error.to_string()))?;
        self.connection.execute(
            "INSERT INTO edit_recipes (photo_id, recipe_version, recipe_json, updated_at)
             VALUES (?1, ?2, ?3, unixepoch())
             ON CONFLICT(photo_id) DO UPDATE SET
                recipe_version = excluded.recipe_version,
                recipe_json = excluded.recipe_json,
                updated_at = excluded.updated_at",
            params![photo_id.0.to_string(), recipe.version, json],
        )?;
        Ok(CatalogEvent::EditRecipeUpdated { photo_id, recipe })
    }

    fn revert_edit_recipe(&self, photo_id: PhotoId) -> Result<CatalogEvent, CatalogError> {
        self.connection.execute(
            "DELETE FROM edit_recipes WHERE photo_id = ?1",
            params![photo_id.0.to_string()],
        )?;
        Ok(CatalogEvent::EditRecipeUpdated {
            photo_id,
            recipe: EditRecipe::default(),
        })
    }

    fn create_album(&self, name: String) -> Result<CatalogEvent, CatalogError> {
        let name = normalize_album_name(name)?;
        let id = AlbumId(Uuid::new_v4());
        let sort_order: i64 = self.connection.query_row(
            "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM albums",
            [],
            |row| row.get(0),
        )?;
        self.connection.execute(
            "INSERT INTO albums (id, name, sort_order) VALUES (?1, ?2, ?3)",
            params![id.0.to_string(), name, sort_order],
        )?;
        Ok(CatalogEvent::AlbumCreated(self.album(id)?))
    }

    fn rename_album(&self, album_id: AlbumId, name: String) -> Result<CatalogEvent, CatalogError> {
        let name = normalize_album_name(name)?;
        let changed = self.connection.execute(
            "UPDATE albums SET name = ?2 WHERE id = ?1",
            params![album_id.0.to_string(), name],
        )?;
        if changed == 0 {
            return Err(CatalogError::UnknownAlbum(album_id));
        }
        Ok(CatalogEvent::AlbumRenamed(self.album(album_id)?))
    }

    fn delete_album(&self, album_id: AlbumId) -> Result<CatalogEvent, CatalogError> {
        let changed = self.connection.execute(
            "DELETE FROM albums WHERE id = ?1",
            params![album_id.0.to_string()],
        )?;
        if changed == 0 {
            return Err(CatalogError::UnknownAlbum(album_id));
        }
        Ok(CatalogEvent::AlbumDeleted(album_id))
    }

    fn reorder_albums(&mut self, album_ids: Vec<AlbumId>) -> Result<CatalogEvent, CatalogError> {
        let current = self
            .load_albums()?
            .into_iter()
            .map(|album| album.id)
            .collect::<Vec<_>>();
        if album_ids.len() != current.len()
            || current.iter().any(|id| !album_ids.contains(id))
            || album_ids
                .iter()
                .collect::<std::collections::HashSet<_>>()
                .len()
                != album_ids.len()
        {
            return Err(CatalogError::Database(
                "album reorder must contain every album exactly once".to_owned(),
            ));
        }
        let transaction = self.connection.transaction()?;
        for (index, album_id) in album_ids.into_iter().enumerate() {
            transaction.execute(
                "UPDATE albums SET sort_order = ?2 WHERE id = ?1",
                params![album_id.0.to_string(), index as i64],
            )?;
        }
        transaction.commit()?;
        Ok(CatalogEvent::AlbumsReordered)
    }

    fn update_album_membership(
        &mut self,
        album_id: AlbumId,
        photo_ids: Vec<PhotoId>,
        add: bool,
    ) -> Result<CatalogEvent, CatalogError> {
        if !self.album_exists(album_id)? {
            return Err(CatalogError::UnknownAlbum(album_id));
        }
        let transaction = self.connection.transaction()?;
        if add {
            let mut next: i64 = transaction.query_row(
                "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM album_photos WHERE album_id = ?1",
                params![album_id.0.to_string()],
                |row| row.get(0),
            )?;
            for photo_id in photo_ids {
                let inserted = transaction.execute(
                    "INSERT OR IGNORE INTO album_photos (album_id, photo_id, sort_order)
                     VALUES (?1, ?2, ?3)",
                    params![album_id.0.to_string(), photo_id.0.to_string(), next],
                )?;
                next += inserted as i64;
            }
        } else {
            for photo_id in photo_ids {
                transaction.execute(
                    "DELETE FROM album_photos WHERE album_id = ?1 AND photo_id = ?2",
                    params![album_id.0.to_string(), photo_id.0.to_string()],
                )?;
            }
        }
        transaction.commit()?;
        Ok(CatalogEvent::AlbumMembershipUpdated(self.album(album_id)?))
    }

    fn album_exists(&self, album_id: AlbumId) -> Result<bool, CatalogError> {
        Ok(self
            .connection
            .query_row(
                "SELECT 1 FROM albums WHERE id = ?1",
                params![album_id.0.to_string()],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    fn album(&self, album_id: AlbumId) -> Result<AlbumRecord, CatalogError> {
        self.load_albums()?
            .into_iter()
            .find(|album| album.id == album_id)
            .ok_or(CatalogError::UnknownAlbum(album_id))
    }
}

impl Catalog for SqliteCatalog {
    fn execute(&mut self, command: CatalogCommand) -> Result<CatalogEvent, CatalogError> {
        match command {
            CatalogCommand::LoadSnapshot => Ok(CatalogEvent::SnapshotLoaded(self.load_snapshot()?)),
            CatalogCommand::AddRoot(path) => Ok(CatalogEvent::RootAdded(self.add_root(path)?)),
            CatalogCommand::RemoveRoot(path) => self.remove_root(path),
            CatalogCommand::ReconcileBatch {
                root,
                scan_id,
                files,
            } => self.reconcile_batch(root, scan_id, files),
            CatalogCommand::LoadRootFileIndex { root } => self.load_root_file_index(root),
            CatalogCommand::MarkSeenBatch {
                root,
                scan_id,
                paths,
            } => self.mark_seen_batch(root, scan_id, paths),
            CatalogCommand::FinishReconcile { root, scan_id } => {
                self.finish_reconcile(root, scan_id)
            }
            CatalogCommand::SetStarred { photo_id, starred } => self.set_starred(photo_id, starred),
            CatalogCommand::SetHidden { photo_id, hidden } => self.set_hidden(photo_id, hidden),
            CatalogCommand::SetCaption { photo_id, caption } => self.set_caption(photo_id, caption),
            CatalogCommand::SetEditRecipe { photo_id, recipe } => {
                self.set_edit_recipe(photo_id, recipe)
            }
            CatalogCommand::RevertEditRecipe { photo_id } => self.revert_edit_recipe(photo_id),
            CatalogCommand::CreateAlbum { name } => self.create_album(name),
            CatalogCommand::RenameAlbum { album_id, name } => self.rename_album(album_id, name),
            CatalogCommand::DeleteAlbum { album_id } => self.delete_album(album_id),
            CatalogCommand::ReorderAlbums { album_ids } => self.reorder_albums(album_ids),
            CatalogCommand::AddPhotosToAlbum {
                album_id,
                photo_ids,
            } => self.update_album_membership(album_id, photo_ids, true),
            CatalogCommand::RemovePhotosFromAlbum {
                album_id,
                photo_ids,
            } => self.update_album_membership(album_id, photo_ids, false),
        }
    }
}

fn migrations() -> Migrations<'static> {
    Migrations::new(vec![
        M::up(
            "CREATE TABLE watched_roots (
            id INTEGER PRIMARY KEY,
            path_key BLOB NOT NULL UNIQUE,
            path_display TEXT NOT NULL,
            added_at INTEGER NOT NULL DEFAULT (unixepoch())
         );

         CREATE TABLE photos (
            id TEXT PRIMARY KEY,
            root_id INTEGER NOT NULL REFERENCES watched_roots(id) ON DELETE CASCADE,
            path_key BLOB NOT NULL,
            path_display TEXT NOT NULL,
            file_size INTEGER NOT NULL,
            modified_ns INTEGER NOT NULL,
            width INTEGER NOT NULL DEFAULT 0,
            height INTEGER NOT NULL DEFAULT 0,
            capture_date INTEGER,
            orientation INTEGER,
            thumbnail_status INTEGER NOT NULL DEFAULT 0,
            last_seen_scan INTEGER NOT NULL,
            indexed_at INTEGER NOT NULL DEFAULT (unixepoch()),
            UNIQUE(root_id, path_key)
         );

         CREATE INDEX photos_root_id ON photos(root_id);
         CREATE INDEX photos_capture_date ON photos(capture_date DESC);
         CREATE INDEX photos_modified_ns ON photos(modified_ns DESC);",
        ),
        M::up(
            "ALTER TABLE photos ADD COLUMN starred INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE photos ADD COLUMN hidden INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE photos ADD COLUMN caption TEXT;
             CREATE INDEX photos_starred ON photos(starred) WHERE starred = 1;
             CREATE INDEX photos_hidden ON photos(hidden) WHERE hidden = 1;",
        ),
        M::up(
            "CREATE TABLE albums (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL COLLATE NOCASE UNIQUE,
                sort_order INTEGER NOT NULL,
                created_at INTEGER NOT NULL DEFAULT (unixepoch())
             );
             CREATE TABLE album_photos (
                album_id TEXT NOT NULL REFERENCES albums(id) ON DELETE CASCADE,
                photo_id TEXT NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
                sort_order INTEGER NOT NULL,
                added_at INTEGER NOT NULL DEFAULT (unixepoch()),
                PRIMARY KEY (album_id, photo_id)
             );
             CREATE INDEX albums_sort_order ON albums(sort_order);
             CREATE INDEX album_photos_album_order
                ON album_photos(album_id, sort_order);
             CREATE INDEX album_photos_photo_id ON album_photos(photo_id);",
        ),
        M::up(
            "CREATE TABLE edit_recipes (
                photo_id TEXT PRIMARY KEY REFERENCES photos(id) ON DELETE CASCADE,
                recipe_version INTEGER NOT NULL DEFAULT 1,
                recipe_json TEXT NOT NULL,
                updated_at INTEGER NOT NULL DEFAULT (unixepoch())
             );
             CREATE INDEX edit_recipes_updated_at ON edit_recipes(updated_at);",
        ),
        M::up(
            "ALTER TABLE photos ADD COLUMN gps_latitude REAL;
             ALTER TABLE photos ADD COLUMN gps_longitude REAL;
             ALTER TABLE photos ADD COLUMN content_hash TEXT;
             CREATE INDEX photos_gps_coordinates
                ON photos(gps_latitude, gps_longitude)
                WHERE gps_latitude IS NOT NULL AND gps_longitude IS NOT NULL;
             CREATE INDEX photos_content_hash
                ON photos(content_hash) WHERE content_hash IS NOT NULL;",
        ),
    ])
}

fn normalize_album_name(name: String) -> Result<String, CatalogError> {
    let name = name.trim();
    if name.is_empty() {
        Err(CatalogError::EmptyAlbumName)
    } else {
        Ok(name.to_owned())
    }
}

fn parse_uuid(value: &str) -> Result<Uuid, rusqlite::Error> {
    Uuid::parse_str(value).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            value.len(),
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })
}

#[cfg(unix)]
fn path_to_bytes(path: &Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    path.as_os_str().as_bytes().to_vec()
}

#[cfg(unix)]
fn bytes_to_path(bytes: Vec<u8>) -> PathBuf {
    use std::os::unix::ffi::OsStringExt;
    std::ffi::OsString::from_vec(bytes).into()
}

#[cfg(windows)]
fn path_to_bytes(path: &Path) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str()
        .encode_wide()
        .flat_map(u16::to_le_bytes)
        .collect()
}

#[cfg(windows)]
fn bytes_to_path(bytes: Vec<u8>) -> PathBuf {
    use std::os::windows::ffi::OsStringExt;
    let wide = bytes
        .chunks_exact(2)
        .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]))
        .collect::<Vec<_>>();
    std::ffi::OsString::from_wide(&wide).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &Path, modified_ns: i64, capture_date: Option<i64>) -> DiscoveredFile {
        DiscoveredFile {
            path: path.to_owned(),
            file_size: 42,
            modified_ns,
            width: 640,
            height: 480,
            capture_date,
            orientation: Some(1),
            gps_latitude: None,
            gps_longitude: None,
        }
    }

    #[test]
    fn migrations_create_latest_catalog_schema() {
        let mut connection = Connection::open_in_memory().unwrap();
        connection
            .pragma_update(None, "foreign_keys", "ON")
            .unwrap();
        migrations().to_latest(&mut connection).unwrap();

        let columns = connection
            .prepare("PRAGMA table_info(photos)")
            .unwrap()
            .query_map([], |row| row.get::<_, String>(1))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        for expected in [
            "width",
            "height",
            "capture_date",
            "orientation",
            "gps_latitude",
            "gps_longitude",
            "content_hash",
            "thumbnail_status",
            "last_seen_scan",
            "starred",
            "hidden",
            "caption",
        ] {
            assert!(columns.iter().any(|column| column == expected));
        }
        for table in ["albums", "album_photos", "edit_recipes"] {
            let exists: bool = connection
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
                    params![table],
                    |row| row.get(0),
                )
                .unwrap();
            assert!(exists, "{table} should be created");
        }
        assert!(connection.execute("DELETE FROM watched_roots", []).is_ok());
    }

    #[test]
    fn reconciliation_updates_metadata_and_removes_stale_rows() {
        let directory = tempfile::tempdir().unwrap();
        let mut catalog = SqliteCatalog::open(&directory.path().join("catalog.sqlite3")).unwrap();
        let root = directory.path().join("photos");
        catalog.add_root(root.clone()).unwrap();
        let first = root.join("first.jpg");
        let stale = root.join("stale.jpg");

        catalog
            .reconcile_batch(
                root.clone(),
                1,
                vec![file(&first, 10, None), file(&stale, 10, None)],
            )
            .unwrap();
        catalog
            .connection
            .execute(
                "UPDATE photos SET content_hash = 'future-hash' WHERE path_display = ?1",
                params![first.to_string_lossy()],
            )
            .unwrap();
        let mut updated = file(&first, 20, Some(1_700_000_000));
        updated.width = 1200;
        updated.height = 800;
        updated.orientation = Some(6);
        updated.gps_latitude = Some(40.689_167);
        updated.gps_longitude = Some(-74.044_444);
        catalog
            .reconcile_batch(root.clone(), 2, vec![updated])
            .unwrap();
        let CatalogEvent::ReconcileFinished { removed } =
            catalog.finish_reconcile(root, 2).unwrap()
        else {
            unreachable!()
        };
        assert_eq!(removed, 1);

        let snapshot = catalog.load_snapshot().unwrap();
        assert_eq!(snapshot.photos.len(), 1);
        assert_eq!(snapshot.photos[0].width, 1200);
        assert_eq!(snapshot.photos[0].height, 800);
        assert_eq!(snapshot.photos[0].capture_date, Some(1_700_000_000));
        assert_eq!(snapshot.photos[0].orientation, Some(6));
        assert_eq!(snapshot.photos[0].gps_latitude, Some(40.689_167));
        assert_eq!(snapshot.photos[0].gps_longitude, Some(-74.044_444));
        assert_eq!(snapshot.photos[0].content_hash, None);
    }

    #[test]
    fn curation_persists_without_changing_originals_or_rescans() {
        let directory = tempfile::tempdir().unwrap();
        let mut catalog = SqliteCatalog::open(&directory.path().join("catalog.sqlite3")).unwrap();
        let root = directory.path().join("photos");
        fs::create_dir(&root).unwrap();
        let original = root.join("favorite.jpg");
        fs::write(&original, b"original bytes").unwrap();
        catalog.add_root(root.clone()).unwrap();
        catalog
            .reconcile_batch(root.clone(), 1, vec![file(&original, 10, None)])
            .unwrap();
        let id = catalog.load_snapshot().unwrap().photos[0].id;

        catalog.set_starred(id, true).unwrap();
        catalog.set_hidden(id, true).unwrap();
        catalog
            .set_caption(id, Some("  A keeper  ".to_owned()))
            .unwrap();
        catalog
            .reconcile_batch(root, 2, vec![file(&original, 20, Some(100))])
            .unwrap();

        let photo = catalog.load_snapshot().unwrap().photos.remove(0);
        assert_eq!(
            photo.curation,
            PhotoCuration {
                starred: true,
                hidden: true,
                caption: Some("A keeper".to_owned()),
            }
        );
        assert_eq!(fs::read(original).unwrap(), b"original bytes");
    }

    #[test]
    fn edit_recipe_persists_separately_and_can_be_reverted() {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("catalog.sqlite3");
        let root = directory.path().join("photos");
        fs::create_dir(&root).unwrap();
        let original = root.join("edited.jpg");
        fs::write(&original, b"original bytes").unwrap();
        let id;
        {
            let mut catalog = SqliteCatalog::open(&database).unwrap();
            catalog.add_root(root.clone()).unwrap();
            catalog
                .reconcile_batch(root, 1, vec![file(&original, 10, None)])
                .unwrap();
            id = catalog.load_snapshot().unwrap().photos[0].id;
            catalog
                .set_edit_recipe(
                    id,
                    EditRecipe {
                        quarter_turns: 1,
                        exposure: 0.5,
                        ..EditRecipe::default()
                    },
                )
                .unwrap();
        }
        let reopened = SqliteCatalog::open(&database).unwrap();
        assert_eq!(
            reopened.load_snapshot().unwrap().photos[0]
                .edit_recipe
                .quarter_turns,
            1
        );
        reopened.revert_edit_recipe(id).unwrap();
        assert!(
            reopened.load_snapshot().unwrap().photos[0]
                .edit_recipe
                .is_original()
        );
        assert_eq!(fs::read(original).unwrap(), b"original bytes");
    }

    #[test]
    fn snapshot_orders_by_capture_date_then_modified_time() {
        let directory = tempfile::tempdir().unwrap();
        let mut catalog = SqliteCatalog::open(&directory.path().join("catalog.sqlite3")).unwrap();
        let root = directory.path().join("photos");
        catalog.add_root(root.clone()).unwrap();
        catalog
            .reconcile_batch(
                root,
                1,
                vec![
                    file(Path::new("/photos/old.jpg"), 300, Some(100)),
                    file(Path::new("/photos/fallback.jpg"), 200, None),
                    file(Path::new("/photos/new.jpg"), 50, Some(400)),
                ],
            )
            .unwrap();

        let names = catalog
            .load_snapshot()
            .unwrap()
            .photos
            .into_iter()
            .map(|photo| {
                photo
                    .path
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect::<Vec<_>>();
        assert_eq!(names, ["new.jpg", "fallback.jpg", "old.jpg"]);
    }

    #[test]
    fn album_crud_membership_and_manual_order_persist() {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("catalog.sqlite3");
        let root = directory.path().join("photos");
        fs::create_dir(&root).unwrap();
        let first = root.join("first.jpg");
        let second = root.join("second.jpg");
        fs::write(&first, b"first original").unwrap();
        fs::write(&second, b"second original").unwrap();

        let travel_id;
        {
            let mut catalog = SqliteCatalog::open(&database).unwrap();
            catalog.add_root(root.clone()).unwrap();
            catalog
                .reconcile_batch(root, 1, vec![file(&first, 1, None), file(&second, 2, None)])
                .unwrap();
            let photos = catalog.load_snapshot().unwrap().photos;
            let first_id = photos.iter().find(|photo| photo.path == first).unwrap().id;
            let second_id = photos.iter().find(|photo| photo.path == second).unwrap().id;

            let CatalogEvent::AlbumCreated(travel) =
                catalog.create_album("  Travel  ".to_owned()).unwrap()
            else {
                unreachable!()
            };
            travel_id = travel.id;
            let CatalogEvent::AlbumCreated(family) =
                catalog.create_album("Family".to_owned()).unwrap()
            else {
                unreachable!()
            };
            catalog
                .update_album_membership(travel_id, vec![second_id, first_id, second_id], true)
                .unwrap();
            catalog
                .rename_album(travel_id, "Road trip".to_owned())
                .unwrap();
            catalog.reorder_albums(vec![family.id, travel_id]).unwrap();
        }

        let mut reopened = SqliteCatalog::open(&database).unwrap();
        let snapshot = reopened.load_snapshot().unwrap();
        assert_eq!(
            snapshot
                .albums
                .iter()
                .map(|album| album.name.as_str())
                .collect::<Vec<_>>(),
            ["Family", "Road trip"]
        );
        let travel = snapshot
            .albums
            .iter()
            .find(|album| album.id == travel_id)
            .unwrap();
        assert_eq!(travel.photo_ids.len(), 2);
        assert_eq!(
            snapshot
                .photos
                .iter()
                .find(|photo| photo.id == travel.photo_ids[0])
                .unwrap()
                .path,
            second
        );

        reopened
            .update_album_membership(travel_id, vec![travel.photo_ids[0]], false)
            .unwrap();
        let remaining = reopened.album(travel_id).unwrap();
        assert_eq!(remaining.photo_ids.len(), 1);
        reopened.delete_album(travel_id).unwrap();
        assert!(
            reopened
                .load_snapshot()
                .unwrap()
                .albums
                .iter()
                .all(|album| album.id != travel_id)
        );
        assert_eq!(fs::read(first).unwrap(), b"first original");
        assert_eq!(fs::read(second).unwrap(), b"second original");
    }
}
