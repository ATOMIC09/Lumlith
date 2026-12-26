//! Unpacking entries: only what a world needs, with names and sizes checked.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use rayon::prelude::*;
use zip::{DateTime, ZipArchive};

use super::archive::{Archive, Entry, Source};
use super::worlds::Found;
use crate::{Edition, Error};

/// The most bytes unpacked for one world.
const MOST_BYTES: u64 = 100_000_000_000;
/// The most bytes of each file that the list of worlds needs; a bigger one is passed over.
const MOST_SMALL: u64 = 64 << 20;

/// True when a part of a name must not be written: a device's name or a reserved character.
fn unsafe_part(part: &str) -> bool {
    let stem = part.split('.').next().unwrap_or("").trim_end();
    let device = ["CON", "PRN", "AUX", "NUL"]
        .iter()
        .any(|d| stem.eq_ignore_ascii_case(d))
        || (stem.len() == 4
            && stem.is_char_boundary(3)
            && (stem[..3].eq_ignore_ascii_case("COM") || stem[..3].eq_ignore_ascii_case("LPT"))
            && stem.ends_with(|c: char| c.is_ascii_digit()));
    device
        || part.ends_with(['.', ' '])
        || part.contains(|c: char| c.is_control() || "<>:\"|?*\\".contains(c))
}

/// True when `name`, relative to a world, would leave it: absolute, with `..` or with a drive.
fn leaves(name: &str) -> bool {
    let name = name.strip_suffix('/').unwrap_or(name);
    !name.is_empty()
        && name
            .split('/')
            .any(|p| matches!(p, "" | "." | "..") || p.contains(':'))
}

fn refused(archive: &Archive, name: &str) -> Error {
    Error::Other(format!(
        "{} holds a file that may not be unpacked: {name}",
        archive.shown
    ))
}

/// Refuses a wanted entry that must not be unpacked to the name `to` in a world's folder.
fn check(archive: &Archive, entry: &Entry, to: &str) -> Result<(), Error> {
    if entry.encrypted {
        return Err(Error::Other(format!(
            "{} is protected by a password",
            archive.shown
        )));
    }
    if entry.link || to.split('/').any(unsafe_part) {
        return Err(refused(archive, &entry.name));
    }
    Ok(())
}

/// Writes the entry to the new file `to` and gives it the entry's time. No more bytes than the
/// entry declares are written, and its checksum is checked.
fn write(zip: &mut ZipArchive<Source>, entry: &Entry, to: &Path, shown: &str) -> Result<(), Error> {
    let damaged = |e: &dyn std::fmt::Display| {
        Error::Damaged(format!("{shown} is damaged at {}: {e}", entry.name))
    };
    let failed = |e: io::Error| Error::Other(format!("could not unpack {shown}: {e}"));
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(failed)?;
    }
    let mut from = zip.by_index(entry.at).map_err(|e| damaged(&e))?;
    let mut file = fs::File::create_new(to).map_err(failed)?;
    let mut buffer = vec![0; 1 << 18];
    let mut written = 0u64;
    loop {
        // The checksum is compared when the end is reached.
        let read = match from.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(damaged(&e)),
        };
        written += read as u64;
        if written > entry.size {
            return Err(damaged(&"more bytes than it declares"));
        }
        file.write_all(&buffer[..read]).map_err(failed)?;
    }
    if written != entry.size {
        return Err(damaged(&"fewer bytes than it declares"));
    }
    if let Some(time) = entry.time.and_then(local_time) {
        file.set_modified(time).map_err(failed)?;
    }
    Ok(())
}

/// Unpacks the entry at place `at` to the file `to`.
pub(super) fn entry(archive: &Archive, at: usize, to: &Path) -> Result<(), Error> {
    let entry = &archive.entries[at];
    check(archive, entry, "")?;
    if entry.size > MOST_BYTES {
        return Err(too_big(archive));
    }
    write(&mut archive.zip.clone(), entry, to, &archive.shown)
}

fn too_big(archive: &Archive) -> Error {
    Error::Other(format!(
        "{} holds a world of more than 100 GB",
        archive.shown
    ))
}

/// The entries a world is drawn from, by where each goes in the world's folder.
fn wanted<'a>(archive: &'a Archive, world: &Found) -> Result<BTreeMap<String, &'a Entry>, Error> {
    for entry in archive.under(&world.dir) {
        if leaves(&entry.name[world.dir.len()..]) {
            return Err(refused(archive, &entry.name));
        }
    }
    let mut wanted = BTreeMap::new();
    // All files under `from`, to the folder `to` of the world; `deep` with their subfolders.
    let mut folder = |from: String, to: &str, deep: bool| -> Result<(), Error> {
        for entry in archive.under(&from) {
            let rest = &entry.name[from.len()..];
            if leaves(rest) {
                return Err(refused(archive, &entry.name));
            }
            let skipped = rest.is_empty() || rest.ends_with('/') || (!deep && rest.contains('/'));
            if !skipped && !(world.edition == Edition::Bedrock && rest == "LOCK") {
                let name = format!("{to}{rest}");
                check(archive, entry, &name)?;
                wanted.insert(name, entry);
            }
        }
        Ok(())
    };
    let small: &[&str] = match world.edition {
        Edition::Bedrock => {
            folder(format!("{}db/", world.dir), "db/", false)?;
            &["level.dat", "levelname.txt", "world_icon.jpeg"]
        }
        Edition::Java => {
            let dimensions = if world.new_layout {
                folder(format!("{}data/", world.dir), "data/", true)?;
                ["overworld", "the_nether", "the_end"].map(|d| format!("dimensions/minecraft/{d}/"))
            } else {
                [String::new(), "DIM-1/".into(), "DIM1/".into()]
            };
            for (slot, to) in dimensions.iter().enumerate() {
                let beside = slot.checked_sub(1).and_then(|i| world.beside[i].clone());
                let from = beside.unwrap_or_else(|| format!("{}{to}", world.dir));
                for kind in ["region/", "entities/", "data/"] {
                    folder(format!("{from}{kind}"), &format!("{to}{kind}"), true)?;
                }
            }
            &["level.dat", "icon.png"]
        }
    };
    for name in small {
        if let Some(at) = archive.find(&format!("{}{name}", world.dir)) {
            check(archive, &archive.entries[at], name)?;
            wanted.insert(name.to_string(), &archive.entries[at]);
        }
    }
    Ok(wanted)
}

/// Unpacks what is needed to draw `world` into the folder `to`.
pub(super) fn world(archive: &Archive, world: &Found, to: &Path) -> Result<(), Error> {
    let wanted = wanted(archive, world)?;
    let bytes = wanted.values().try_fold(0u64, |sum, e| {
        sum.checked_add(e.size).filter(|&s| s <= MOST_BYTES)
    });
    if bytes.is_none() {
        return Err(too_big(archive));
    }
    // The folders that tell what the world is, even when empty.
    let folder = match world.edition {
        Edition::Bedrock => "db",
        Edition::Java if world.new_layout => "dimensions/minecraft/overworld/region",
        Edition::Java => "region",
    };
    fs::create_dir_all(to.join(folder))
        .map_err(|e| Error::Other(format!("could not unpack {}: {e}", archive.shown)))?;
    let files: Vec<(PathBuf, &Entry)> = wanted
        .into_iter()
        .map(|(name, entry)| {
            (
                name.split('/').fold(to.to_path_buf(), |p, n| p.join(n)),
                entry,
            )
        })
        .collect();
    files.par_iter().try_for_each_init(
        || archive.zip.clone(),
        |zip, (to, entry)| write(zip, entry, to, &archive.shown),
    )
}

/// Unpacks the files the list of worlds reads into `to`, and gives the time of `level.dat`.
pub(super) fn small_files(
    archive: &Archive,
    world: &Found,
    to: &Path,
) -> Result<Option<SystemTime>, Error> {
    let (folder, names): (&str, &[&str]) = match world.edition {
        Edition::Bedrock => ("db", &["level.dat", "levelname.txt", "world_icon.jpeg"]),
        Edition::Java => ("region", &["level.dat", "icon.png"]),
    };
    // An empty folder of this name is what the list takes for a world of the edition.
    fs::create_dir_all(to.join(folder))
        .map_err(|e| Error::Other(format!("could not unpack {}: {e}", archive.shown)))?;
    let mut changed = None;
    let mut zip = archive.zip.clone();
    for name in names {
        let Some(at) = archive.find(&format!("{}{name}", world.dir)) else {
            continue;
        };
        let entry = &archive.entries[at];
        check(archive, entry, name)?;
        if *name == "level.dat" {
            changed = entry.time.and_then(local_time);
        }
        // `level.dat` is kept, however big, so that the world is listed.
        if entry.size <= MOST_SMALL {
            write(&mut zip, entry, &to.join(name), &archive.shown)?;
        } else if *name == "level.dat" {
            fs::write(to.join(name), [])
                .map_err(|e| Error::Other(format!("could not unpack {}: {e}", archive.shown)))?;
        }
    }
    Ok(changed)
}

/// Seconds from 1970 to a date and time of the calendar.
fn seconds(year: u16, month: u8, day: u8, hour: u8, minute: u8, second: u8) -> u64 {
    // Years counted from March, so that the leap day is the last one of a year.
    let year = u64::from(year) - u64::from(month < 3);
    let month = (u64::from(month) + 9) % 12;
    let days =
        year * 365 + year / 4 - year / 100 + year / 400 + (month * 153 + 2) / 5 + u64::from(day)
            - 1;
    // The day of 1 January 1970 counted the same way.
    let days = days.saturating_sub(719_468);
    ((days * 24 + u64::from(hour)) * 60 + u64::from(minute)) * 60 + u64::from(second)
}

/// The moment of an entry's date, which is local time. Outside Windows it is taken as UTC.
pub(super) fn local_time(time: DateTime) -> Option<SystemTime> {
    let fields = (
        time.year(),
        time.month(),
        time.day(),
        time.hour(),
        time.minute(),
        time.second(),
    );
    if !(1..=12).contains(&fields.1) || fields.2 == 0 {
        return None;
    }
    #[cfg(windows)]
    let fields = {
        use windows_sys::Win32::Foundation::SYSTEMTIME;
        use windows_sys::Win32::System::Time::TzSpecificLocalTimeToSystemTime;
        let local = SYSTEMTIME {
            wYear: fields.0,
            wMonth: fields.1.into(),
            wDayOfWeek: 0,
            wDay: fields.2.into(),
            wHour: fields.3.into(),
            wMinute: fields.4.into(),
            wSecond: fields.5.into(),
            wMilliseconds: 0,
        };
        let mut utc = local;
        // SAFETY: both point to a whole SYSTEMTIME; no time zone means the system's own.
        let done = unsafe { TzSpecificLocalTimeToSystemTime(std::ptr::null(), &local, &mut utc) };
        if done == 0 {
            return None;
        }
        (
            utc.wYear,
            utc.wMonth as u8,
            utc.wDay as u8,
            utc.wHour as u8,
            utc.wMinute as u8,
            utc.wSecond as u8,
        )
    };
    let (year, month, day, hour, minute, second) = fields;
    let since = Duration::from_secs(seconds(year, month, day, hour, minute, second));
    SystemTime::UNIX_EPOCH.checked_add(since)
}
