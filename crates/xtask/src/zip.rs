//! Writing a zip file.

use std::io::Write as _;
use std::time::SystemTime;

use flate2::write::DeflateEncoder;
use flate2::{Compression, Crc};

/// The version of the format needed to read the files: the first with deflate.
const NEEDED: u16 = 20;
const DEFLATE: u16 = 8;

/// The zip of these files (name with forward slashes, content), all dated `now` (UTC).
pub fn write(files: &[(String, Vec<u8>)], now: SystemTime) -> std::io::Result<Vec<u8>> {
    let (time, date) = dos_time(now);
    let too_big = |_| std::io::Error::other("too big for a zip without extensions");
    let mut out = Vec::new();
    let mut list = Vec::new();
    for (name, data) in files {
        let mut crc = Crc::new();
        crc.update(data);
        let mut packer = DeflateEncoder::new(Vec::new(), Compression::best());
        packer.write_all(data)?;
        let packed = packer.finish()?;
        let offset = u32::try_from(out.len()).map_err(too_big)?;

        // What the entry before the data and the entry in the list share.
        let mut shared = Vec::new();
        for v in [NEEDED, 0, DEFLATE, time, date] {
            shared.extend(v.to_le_bytes());
        }
        for v in [
            crc.sum(),
            u32::try_from(packed.len()).map_err(too_big)?,
            u32::try_from(data.len()).map_err(too_big)?,
        ] {
            shared.extend(v.to_le_bytes());
        }
        // Length of the name, and of the extra field.
        shared.extend((name.len() as u16).to_le_bytes());
        shared.extend(0u16.to_le_bytes());

        out.extend(0x0403_4b50u32.to_le_bytes());
        out.extend(&shared);
        out.extend(name.as_bytes());
        out.extend(&packed);

        list.extend(0x0201_4b50u32.to_le_bytes());
        list.extend(NEEDED.to_le_bytes());
        list.extend(&shared);
        // No comment, first disk, no attributes.
        list.extend([0u8; 10]);
        list.extend(offset.to_le_bytes());
        list.extend(name.as_bytes());
    }
    let start = u32::try_from(out.len()).map_err(too_big)?;
    let count = files.len() as u16;
    out.extend(&list);
    out.extend(0x0605_4b50u32.to_le_bytes());
    for v in [0, 0, count, count] {
        out.extend(v.to_le_bytes());
    }
    out.extend(u32::try_from(list.len()).map_err(too_big)?.to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    Ok(out)
}

/// The time and date as a zip holds them: two-second steps, years from 1980.
fn dos_time(now: SystemTime) -> (u16, u16) {
    let seconds = now
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let (mut days, rest) = (seconds / 86_400, seconds % 86_400);
    let leap = |y: u64| y.is_multiple_of(4) && !y.is_multiple_of(100) || y.is_multiple_of(400);
    let mut year = 1970;
    while days >= 365 + u64::from(leap(year)) {
        days -= 365 + u64::from(leap(year));
        year += 1;
    }
    let february = 28 + u64::from(leap(year));
    let mut month = 1;
    for length in [31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] {
        if days < length {
            break;
        }
        days -= length;
        month += 1;
    }
    if year < 1980 {
        return (0, 1 << 5 | 1);
    }
    let time = (rest / 3600) << 11 | (rest / 60 % 60) << 5 | (rest % 60 / 2);
    let date = (year - 1980) << 9 | month << 5 | (days + 1);
    (time as u16, date as u16)
}

#[cfg(test)]
mod tests {
    use std::io::Read as _;
    use std::time::Duration;

    use super::*;

    #[test]
    fn reads_back() {
        let files = [("a/b.txt".to_string(), b"text text text".to_vec())];
        let zip = write(&files, SystemTime::UNIX_EPOCH).unwrap();
        let packed = u32::from_le_bytes(zip[18..22].try_into().unwrap()) as usize;
        let start = 30 + files[0].0.len();
        let mut data = Vec::new();
        flate2::read::DeflateDecoder::new(&zip[start..start + packed])
            .read_to_end(&mut data)
            .unwrap();
        assert_eq!(data, files[0].1);
        assert_eq!(&zip[zip.len() - 22..][..4], b"PK\x05\x06");
    }

    #[test]
    fn date_of_a_leap_day() {
        // 2024-02-29 12:30:10 UTC.
        let (time, date) = dos_time(SystemTime::UNIX_EPOCH + Duration::from_secs(1_709_209_810));
        assert_eq!(date, (2024 - 1980) << 9 | 2 << 5 | 29);
        assert_eq!(time, 12 << 11 | 30 << 5 | 5);
    }
}
