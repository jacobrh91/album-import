//! Copy a single Photos album off a USB-connected iPhone.
//!
//! 1. Connect to the phone over USB and open its media file service (AFC).
//! 2. Copy the phone's Photos database to a temp folder.
//! 3. Look up which files belong to the requested album.
//! 4. Copy those files (plus Live Photo videos) to the output folder.

mod device;
mod library;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use clap::Parser;

use device::Device;
use library::{Album, Asset, Library};

/// Seconds between the Unix epoch and Core Data's epoch (2001-01-01 UTC).
const CORE_DATA_EPOCH: f64 = 978_307_200.0;

#[derive(Parser)]
#[command(
    version,
    about = "Copy one Photos album from a USB-connected iPhone to this Mac"
)]
struct Args {
    /// List the albums on the phone and exit
    #[arg(long, conflicts_with_all = ["album", "out"])]
    list_albums: bool,

    /// Name of the album to copy (case-insensitive)
    #[arg(long, required_unless_present = "list_albums", requires = "out")]
    album: Option<String>,

    /// Folder to copy the album into (created if needed)
    #[arg(long)]
    out: Option<PathBuf>,

    /// Don't copy the video part of Live Photos
    #[arg(long)]
    no_live: bool,

    /// Device UDID, if more than one iPhone is connected
    #[arg(long)]
    udid: Option<String>,
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();
    let mut device = Device::connect(args.udid.as_deref()).await?;

    let tmp = std::env::temp_dir().join(format!("album-import-{}", std::process::id()));
    std::fs::create_dir_all(&tmp)?;
    let result = run(&args, &mut device, &tmp).await;
    let _ = std::fs::remove_dir_all(&tmp);
    result
}

async fn run(args: &Args, device: &mut Device, tmp: &Path) -> Result<()> {
    let library = Library::open(&fetch_database(device, tmp).await?)?;
    let albums = library.albums()?;

    match (&args.album, &args.out) {
        (Some(name), Some(out)) => {
            let album = find_album(&albums, name)?;
            copy_album(device, &library, album, out, !args.no_live).await
        }
        _ => {
            println!("{:>6}  ALBUM", "ITEMS");
            for album in &albums {
                println!("{:>6}  {}", album.count, album.title);
            }
            Ok(())
        }
    }
}

/// Copy `Photos.sqlite` and its write-ahead log (which holds recent changes)
/// from the phone into `tmp`.
async fn fetch_database(device: &mut Device, tmp: &Path) -> Result<PathBuf> {
    let db = tmp.join("Photos.sqlite");
    device
        .copy_file("/PhotoData/Photos.sqlite", &db)
        .await
        .context("could not read the Photos database from the phone")?;
    for suffix in ["-wal", "-shm"] {
        let name = format!("Photos.sqlite{suffix}");
        // Optional: absent when the database has no pending changes.
        let _ = device
            .copy_file(&format!("/PhotoData/{name}"), &tmp.join(name))
            .await;
    }
    Ok(db)
}

fn find_album<'a>(albums: &'a [Album], name: &str) -> Result<&'a Album> {
    let matches: Vec<&Album> = albums
        .iter()
        .filter(|a| a.title.eq_ignore_ascii_case(name))
        .collect();
    match matches.as_slice() {
        [one] => Ok(one),
        [] => bail!("no album named {name:?}; run with --list-albums to see them"),
        _ => bail!(
            "{} albums are named {name:?}; rename one on the phone",
            matches.len()
        ),
    }
}

async fn copy_album(
    device: &mut Device,
    library: &Library,
    album: &Album,
    out: &Path,
    include_live: bool,
) -> Result<()> {
    let assets = library.assets(album)?;
    println!("Album {:?}: {} items", album.title, assets.len());
    std::fs::create_dir_all(out).with_context(|| format!("creating {}", out.display()))?;

    let (mut copied, mut skipped, mut failed) = (0, 0, 0);
    let mut used_names = HashSet::new();

    for (i, asset) in assets.iter().enumerate() {
        for name in files_for(device, asset, include_live).await {
            let src = format!("/{}/{}", asset.dir, name);
            // Two phone folders can both hold IMG_0001.HEIC; prefix the folder
            // name on a repeat so nothing gets overwritten.
            let local_name = if used_names.insert(name.clone()) {
                name
            } else {
                format!("{}_{}", asset.dir.replace('/', "_"), name)
            };
            let dest = out.join(&local_name);
            print!("[{}/{}] {local_name} ", i + 1, assets.len());

            if dest.exists() {
                println!("(already there)");
                skipped += 1;
                continue;
            }
            match device.copy_file(&src, &dest).await {
                Ok(bytes) => {
                    if let Some(t) = asset.created {
                        set_modified(&dest, t);
                    }
                    println!("{:.1} MB", bytes as f64 / 1_048_576.0);
                    copied += 1;
                }
                Err(e) => {
                    println!("NOT COPIED: {e}");
                    failed += 1;
                }
            }
        }
    }

    println!("\nDone: {copied} copied, {skipped} already present, {failed} not copied.");
    if failed > 0 {
        println!(
            "Files that can't be copied are usually stored only in iCloud \
             (\"Optimize iPhone Storage\"). Open them on the phone to download them, then run again."
        );
    }
    Ok(())
}

/// The asset's own file, plus its Live Photo video (`IMG_1234.MOV`) if present.
async fn files_for(device: &mut Device, asset: &Asset, include_live: bool) -> Vec<String> {
    let mut files = vec![asset.filename.clone()];
    if include_live
        && asset.is_photo
        && let Some(stem) = Path::new(&asset.filename).file_stem()
    {
        let mov = format!("{}.MOV", stem.to_string_lossy());
        if device.exists(&format!("/{}/{}", asset.dir, mov)).await {
            files.push(mov);
        }
    }
    files
}

/// Set the file's modified time to when the photo was taken.
fn set_modified(path: &Path, core_data_secs: f64) {
    let unix = core_data_secs + CORE_DATA_EPOCH;
    if unix <= 0.0 {
        return;
    }
    let time = UNIX_EPOCH + Duration::from_secs_f64(unix);
    if let Ok(file) = std::fs::File::options().write(true).open(path) {
        let _ = file.set_modified(time);
    }
}
