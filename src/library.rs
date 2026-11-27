//! Reading albums and their photos from a copy of the phone's `Photos.sqlite`.

use std::path::Path;

use anyhow::{Result, bail};
use rusqlite::{Connection, OpenFlags};

pub struct Album {
    pub pk: i64,
    pub title: String,
    pub count: i64,
}

pub struct Asset {
    /// Folder on the phone, e.g. `DCIM/105APPLE`.
    pub dir: String,
    /// File name, e.g. `IMG_5123.HEIC`.
    pub filename: String,
    /// Capture time in Core Data seconds (since 2001-01-01 UTC).
    pub created: Option<f64>,
    pub is_photo: bool,
}

/// `ZGENERICALBUM.ZKIND` value for albums the user created.
const USER_ALBUM_KIND: i64 = 2;

pub struct Library {
    db: Connection,
    /// Album/asset join table and its two key columns.
    join: (String, String, String),
}

impl Library {
    pub fn open(path: &Path) -> Result<Self> {
        // Read-write so SQLite can apply the copied -wal file; this is a
        // temporary copy, the phone's database is never touched.
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        let join = find_join_table(&db)?;
        Ok(Self { db, join })
    }

    /// User-created albums that aren't deleted, sorted by name.
    pub fn albums(&self) -> Result<Vec<Album>> {
        let (jt, album_col, asset_col) = &self.join;
        let not_trashed = if has_column(&self.db, "ZGENERICALBUM", "ZTRASHEDSTATE") {
            "AND COALESCE(al.ZTRASHEDSTATE, 0) = 0"
        } else {
            ""
        };
        let sql = format!(
            "SELECT al.Z_PK, al.ZTITLE,
                    (SELECT COUNT(*) FROM {jt} j JOIN ZASSET a ON a.Z_PK = j.{asset_col}
                      WHERE j.{album_col} = al.Z_PK AND COALESCE(a.ZTRASHEDSTATE, 0) = 0)
               FROM ZGENERICALBUM al
              WHERE al.ZKIND = {USER_ALBUM_KIND} AND al.ZTITLE IS NOT NULL {not_trashed}
              ORDER BY al.ZTITLE COLLATE NOCASE"
        );
        let mut stmt = self.db.prepare(&sql)?;
        let rows = stmt.query_map([], |r| {
            Ok(Album {
                pk: r.get(0)?,
                title: r.get(1)?,
                count: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The album's photos and videos that aren't deleted, oldest first.
    pub fn assets(&self, album: &Album) -> Result<Vec<Asset>> {
        let (jt, album_col, asset_col) = &self.join;
        let sql = format!(
            "SELECT a.ZDIRECTORY, a.ZFILENAME, a.ZDATECREATED, a.ZKIND
               FROM {jt} j JOIN ZASSET a ON a.Z_PK = j.{asset_col}
              WHERE j.{album_col} = ?1 AND COALESCE(a.ZTRASHEDSTATE, 0) = 0
                AND a.ZDIRECTORY IS NOT NULL AND a.ZFILENAME IS NOT NULL
              ORDER BY a.ZDATECREATED"
        );
        let mut stmt = self.db.prepare(&sql)?;
        let rows = stmt.query_map([album.pk], |r| {
            Ok(Asset {
                dir: r.get(0)?,
                filename: r.get(1)?,
                created: r.get(2)?,
                // ZASSET.ZKIND: 0 = photo, 1 = video
                is_photo: r.get::<_, Option<i64>>(3)?.unwrap_or(0) == 0,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

/// Apple renames the album/asset join table between iOS versions
/// (`Z_26ASSETS`, `Z_28ASSETS`, `Z_33ASSETS`, ...), so find it by its columns.
fn find_join_table(db: &Connection) -> Result<(String, String, String)> {
    let mut stmt = db.prepare(
        "SELECT name FROM sqlite_master
          WHERE type = 'table' AND name LIKE 'Z\\_%ASSETS' ESCAPE '\\'",
    )?;
    let tables: Vec<String> = stmt
        .query_map([], |r| r.get(0))?
        .collect::<Result<_, _>>()?;

    for table in tables {
        let mut info = db.prepare(&format!("PRAGMA table_info({table})"))?;
        let cols: Vec<String> = info
            .query_map([], |r| r.get(1))?
            .collect::<Result<_, _>>()?;
        let album_col = cols
            .iter()
            .find(|c| c.starts_with("Z_") && c.ends_with("ALBUMS"));
        let asset_col = cols
            .iter()
            .find(|c| c.starts_with("Z_") && c.ends_with("ASSETS") && !c.starts_with("Z_FOK"));
        if let (Some(album), Some(asset)) = (album_col, asset_col) {
            return Ok((table, album.clone(), asset.clone()));
        }
    }
    bail!("could not find the album/photo link table in this iOS version's Photos database")
}

fn has_column(db: &Connection, table: &str, col: &str) -> bool {
    db.prepare(&format!("SELECT {col} FROM {table} LIMIT 0"))
        .is_ok()
}
