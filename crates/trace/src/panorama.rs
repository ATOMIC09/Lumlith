//! Telling viewers of 360 degree pictures that a PNG is one.

use std::path::Path;

use crate::render::write_whole;

/// The bytes of a PNG before the first chunk after `IHDR`: the signature and that chunk.
const HEAD: usize = 8 + 4 + 4 + 13 + 4;

/// The XMP packet that says an equirectangular picture of `width` x `height` is the whole sphere.
fn packet(width: u32, height: u32) -> String {
    format!(
        r#"<?xpacket begin="{bom}" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about="" xmlns:GPano="http://ns.google.com/photos/1.0/panorama/">
   <GPano:ProjectionType>equirectangular</GPano:ProjectionType>
   <GPano:UsePanoramaViewer>True</GPano:UsePanoramaViewer>
   <GPano:CroppedAreaImageWidthPixels>{width}</GPano:CroppedAreaImageWidthPixels>
   <GPano:CroppedAreaImageHeightPixels>{height}</GPano:CroppedAreaImageHeightPixels>
   <GPano:FullPanoWidthPixels>{width}</GPano:FullPanoWidthPixels>
   <GPano:FullPanoHeightPixels>{height}</GPano:FullPanoHeightPixels>
   <GPano:CroppedAreaLeftPixels>0</GPano:CroppedAreaLeftPixels>
   <GPano:CroppedAreaTopPixels>0</GPano:CroppedAreaTopPixels>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>
<?xpacket end="w"?>"#,
        bom = '\u{feff}'
    )
}

/// The checksum of a PNG chunk (CRC-32).
fn crc(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |mut c, &b| {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = (c >> 1) ^ (0xedb8_8320 & (c & 1).wrapping_neg());
        }
        c
    })
}

/// Puts the XMP packet of a 360 degree picture into the PNG at `path`, as an `iTXt` chunk.
pub fn mark_panorama(path: &Path) -> Result<(), String> {
    let failed = |e: String| format!("{}: {e}", path.display());
    let png = std::fs::read(path).map_err(|e| failed(e.to_string()))?;
    if png.len() < HEAD || png[12..16] != *b"IHDR" {
        return Err(failed("not a PNG".to_string()));
    }
    let number = |at: usize| u32::from_be_bytes([png[at], png[at + 1], png[at + 2], png[at + 3]]);
    // The type and the data: keyword, no compression, no language and no translated keyword.
    let mut chunk = b"iTXtXML:com.adobe.xmp\0\0\0\0\0".to_vec();
    chunk.extend_from_slice(packet(number(16), number(20)).as_bytes());
    let length = u32::try_from(chunk.len() - 4).map_err(|e| failed(e.to_string()))?;
    let sum = crc(&chunk);
    write_whole(path, |part| {
        let out = [
            &png[..HEAD],
            &length.to_be_bytes(),
            &chunk,
            &sum.to_be_bytes(),
            &png[HEAD..],
        ]
        .concat();
        std::fs::write(part, out).map_err(|e| e.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Image;

    #[test]
    fn a_marked_png_keeps_its_pixels_and_says_what_it_is() {
        assert_eq!(crc(b"IEND"), 0xae42_6082);
        let dir = std::env::temp_dir().join(format!("lumlith-trace-360-{}", std::process::id()));
        let path = dir.join("a.png");
        let image = Image {
            width: 8,
            height: 4,
            rgb: (0..96).collect(),
        };
        crate::write_png(&path, &image).unwrap();
        mark_panorama(&path).unwrap();
        // The decoder checks the chunks' sums.
        let mut reader =
            png::Decoder::new(std::io::BufReader::new(std::fs::File::open(&path).unwrap()))
                .read_info()
                .unwrap();
        let mut rgb = vec![0; 96];
        reader.next_frame(&mut rgb).unwrap();
        assert_eq!(rgb, image.rgb);
        let text = &reader.info().utf8_text[0];
        assert_eq!(text.keyword, "XML:com.adobe.xmp");
        let text = text.get_text().unwrap();
        assert!(text.contains(">equirectangular<"));
        assert!(text.contains("FullPanoWidthPixels>8<"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
