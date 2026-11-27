# album-import

Copy a single Photos album from a USB-connected iPhone to a folder on your Mac.

The Photos app and Image Capture only show the iPhone's whole camera roll when
importing over USB. They can't import one album. This tool reads the phone's
album list and copies only the photos in the album you pick, at full quality.

## Requirements

- macOS (it uses the system's `usbmuxd` to talk to the phone; nothing else to install)
- Rust 1.88+ (edition 2024)
- An iPhone connected by USB, unlocked, and set to trust this Mac

## Usage

```bash
cargo build --release
```

List the albums on the phone:

```bash
./target/release/album-import --list-albums
```

Copy one album into a folder (created if needed):

```bash
./target/release/album-import --album "Lake Louise" --out ~/Desktop/"Lake Louise"
```

| Option | Description |
| --- | --- |
| `--list-albums` | List the albums on the phone and exit |
| `--album <NAME>` | Album to copy (case-insensitive) |
| `--out <FOLDER>` | Folder to copy it into |
| `--no-live` | Skip the video part of Live Photos |
| `--udid <UDID>` | Pick a phone when more than one is connected |

Re-running into the same folder skips files that are already there, so an
interrupted import can be resumed. Each copied file's modified date is set to
when the photo was taken.

## How it works

1. Connects to the phone over USB and opens AFC (Apple File Conduit), the
   service that exposes the phone's `DCIM` and `PhotoData` folders.
2. Copies the phone's Photos database (`PhotoData/Photos.sqlite`) to a temp folder.
3. Finds the album's photos in that database (`ZGENERICALBUM` → join table → `ZASSET`).
   The join table's name changes between iOS versions, so it's detected at runtime.
4. Copies each photo from `DCIM/...`, plus its Live Photo `.MOV` if there is one.

The phone is only read from, never written to.

## Limitations

- **iCloud "Optimize iPhone Storage"**: originals stored only in iCloud aren't
  on the phone, so they're reported as not copied. Open them on the phone to
  download them, then run again.
- **Edits**: the original files are copied, not edited versions.
- **Albums with the same name**: if two albums share a name, rename one on the phone.
- Only albums you created are listed (not smart albums like Favorites or Screenshots).
