//! FLAC in Ogg (`.oga`, also as `.ogg`), which lofty does not read: its
//! header packets made into a native FLAC's metadata (`fLaC`, STREAMINFO,
//! then the other blocks: VORBIS_COMMENT, PICTURE), which lofty then reads
//! as a FLAC's (`tags::open`). The first packet is `0x7F FLAC`, the mapping's
//! version and the count of the header packets that follow, `fLaC` and the
//! STREAMINFO block; each next header packet is one metadata block.

use std::io::Read;
use std::path::Path;

/// The most bytes of headers read: a cover of a few megabytes fits.
const MOST: usize = 32 << 20;

/// The FLAC metadata of the Ogg at `path`, if it holds FLAC; `None` for any
/// other Ogg (Vorbis) or a file that is no Ogg.
pub fn header(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    let mut file = std::io::BufReader::new(std::fs::File::open(path)?);
    let mut packets: Vec<Vec<u8>> = Vec::new();
    let mut packet = Vec::new();
    let mut serial = None;
    // The header packets after the first (from its count; 0: not known,
    // then up to the block marked last).
    let mut wanted: Option<usize> = None;
    let mut read = 0usize;
    loop {
        let mut head = [0u8; 27];
        if file.read_exact(&mut head).is_err() || &head[..4] != b"OggS" {
            return Ok(None);
        }
        // A file cut short: what it holds is no FLAC read here.
        let mut lacing = vec![0u8; usize::from(head[26])];
        if file.read_exact(&mut lacing).is_err() {
            return Ok(None);
        }
        let body_len: usize = lacing.iter().map(|&l| usize::from(l)).sum();
        let mut body = vec![0u8; body_len];
        if file.read_exact(&mut body).is_err() {
            return Ok(None);
        }
        read += 27 + lacing.len() + body_len;
        // Only the first stream's pages (a file may interleave others).
        let this = u32::from_le_bytes([head[14], head[15], head[16], head[17]]);
        if *serial.get_or_insert(this) != this {
            continue;
        }
        let mut at = 0;
        for &l in &lacing {
            packet.extend_from_slice(&body[at..at + usize::from(l)]);
            at += usize::from(l);
            if l == 255 {
                continue;
            }
            let done = std::mem::take(&mut packet);
            if packets.is_empty() {
                if done.len() < 51 || &done[..5] != b"\x7fFLAC" || &done[9..13] != b"fLaC" {
                    return Ok(None);
                }
                wanted = Some(usize::from(u16::from_be_bytes([done[7], done[8]])));
                packets.push(done);
            } else {
                // A frame (its sync, 0xFFF8) and not a block (type 127 is
                // none): the headers ended unmarked.
                if done.first() == Some(&0xff) {
                    return Ok(Some(native(&packets)));
                }
                let last_block = done.first().is_some_and(|b| b & 0x80 != 0);
                packets.push(done);
                if last_block {
                    wanted = Some(packets.len() - 1);
                }
            }
            if wanted.is_some_and(|n| n > 0 && packets.len() > n) {
                return Ok(Some(native(&packets)));
            }
        }
        if read > MOST {
            return Ok((!packets.is_empty()).then(|| native(&packets)));
        }
    }
}

/// `fLaC` and the blocks of `packets` (the first's from its STREAMINFO on),
/// the last marked last.
fn native(packets: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"fLaC".to_vec();
    let mut starts = Vec::new();
    for (i, p) in packets.iter().enumerate() {
        let block = if i == 0 { &p[13..] } else { &p[..] };
        if block.len() < 4 {
            continue;
        }
        starts.push(out.len());
        out.extend_from_slice(block);
    }
    for (i, &s) in starts.iter().enumerate() {
        if i + 1 == starts.len() {
            out[s] |= 0x80;
        } else {
            out[s] &= 0x7f;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An Ogg page of `packets`, each under 255 bytes or not (laced in
    /// pieces of 255).
    fn page(serial: u32, packets: &[&[u8]]) -> Vec<u8> {
        let mut lacing = Vec::new();
        let mut body = Vec::new();
        for p in packets {
            let mut n = p.len();
            while n >= 255 {
                lacing.push(255);
                n -= 255;
            }
            lacing.push(n as u8);
            body.extend_from_slice(p);
        }
        let mut out = b"OggS".to_vec();
        out.extend_from_slice(&[0; 10]);
        out.extend_from_slice(&serial.to_le_bytes());
        out.extend_from_slice(&[0; 8]);
        out.push(lacing.len() as u8);
        out.extend(lacing);
        out.extend(body);
        out
    }

    fn first_packet(headers: u16) -> Vec<u8> {
        let mut p = b"\x7fFLAC\x01\x00".to_vec();
        p.extend_from_slice(&headers.to_be_bytes());
        p.extend_from_slice(b"fLaC");
        // STREAMINFO, not marked last, 34 bytes.
        p.extend_from_slice(&[0x00, 0, 0, 34]);
        p.extend_from_slice(&[7u8; 34]);
        p
    }

    /// The header packets, a comment of 300 bytes across the lacing, of
    /// another stream's page between, make `fLaC`, STREAMINFO and the
    /// comment marked last.
    #[test]
    fn headers_make_a_native_flac() {
        let mut comment = vec![0x04, 0, 0x01, 0x2c];
        comment.extend_from_slice(&[9u8; 300]);
        let mut bytes = page(5, &[&first_packet(1)]);
        bytes.extend(page(6, &[b"another stream"]));
        bytes.extend(page(5, &[&comment]));
        let dir = std::env::temp_dir().join(format!("metalamp_ogg_flac_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.oga");
        std::fs::write(&path, &bytes).unwrap();
        let flac = header(&path).unwrap().unwrap();
        assert_eq!(&flac[..8], b"fLaC\x00\x00\x00\x22");
        assert_eq!(flac.len(), 4 + 38 + 304);
        assert_eq!(&flac[42..46], &[0x84, 0, 0x01, 0x2c]);
        // Its tags are not written: lofty would take it for a Vorbis.
        assert!(crate::library::edit::writable(&path));
        assert!(!crate::library::edit::can_write(&path));
        // A Vorbis is not FLAC.
        std::fs::write(&path, page(5, &[b"\x01vorbis and the rest of it, long enough to be a header...."]))
            .unwrap();
        assert_eq!(header(&path).unwrap(), None);
        assert!(crate::library::edit::can_write(&path));
        std::fs::write(&path, b"not an Ogg").unwrap();
        assert_eq!(header(&path).unwrap(), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
