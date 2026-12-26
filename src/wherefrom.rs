//! The first string of macOS's `kMDItemWhereFroms` attribute, a binary plist
//! holding an array of URLs. The bytes are UNTRUSTED: every read is a checked
//! slice, exactly two objects are visited, nothing recurses, and no size the
//! plist declares is ever allocated.

fn uint(bytes: &[u8]) -> Option<usize> {
    if !(1..=8).contains(&bytes.len()) {
        return None;
    }
    let value = bytes.iter().fold(0u64, |n, &b| (n << 8) | u64::from(b));
    usize::try_from(value).ok()
}

/// An object's type nibble, its element count, and the bytes after its header.
fn object(bytes: &[u8]) -> Option<(u8, usize, &[u8])> {
    let (&marker, rest) = bytes.split_first()?;
    let (kind, low) = (marker >> 4, marker & 15);
    if low < 15 {
        return Some((kind, usize::from(low), rest));
    }
    // A count of 15 or more follows as an integer object of 1 to 8 bytes.
    let (&int, rest) = rest.split_first()?;
    if !(0x10..=0x13).contains(&int) {
        return None;
    }
    let (count, rest) = rest.split_at_checked(1 << (int & 15))?;
    Some((kind, uint(count)?, rest))
}

pub fn first_string(plist: &[u8]) -> Option<String> {
    let (body, trailer) = plist.split_last_chunk::<32>()?;
    if !body.starts_with(b"bplist00") {
        return None;
    }
    let (offset_size, ref_size) = (usize::from(trailer[6]), usize::from(trailer[7]));
    let top = uint(&trailer[16..24])?;
    let table = uint(&trailer[24..])?;
    let resolve = |index: usize| {
        let entry = table.checked_add(index.checked_mul(offset_size)?)?;
        let offset = uint(body.get(entry..)?.get(..offset_size)?)?;
        object(body.get(offset..)?)
    };
    let (0xA, 1.., refs) = resolve(top)? else {
        return None;
    };
    match resolve(uint(refs.get(..ref_size)?)?)? {
        (5, len, text) => Some(String::from_utf8_lossy(text.get(..len)?).into_owned()),
        (6, len, text) => {
            let units = text.get(..len.checked_mul(2)?)?.as_chunks::<2>().0;
            let units: Vec<u16> = units.iter().map(|u| u16::from_be_bytes(*u)).collect();
            Some(String::from_utf16_lossy(&units))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `objects` laid out in order, one-byte offsets and refs, object 0 on top.
    fn plist(objects: &[&[u8]]) -> Vec<u8> {
        let mut out = b"bplist00".to_vec();
        let mut offsets = Vec::new();
        for object in objects {
            offsets.push(out.len() as u8);
            out.extend(*object);
        }
        let table = out.len() as u64;
        out.extend(&offsets);
        out.extend([0, 0, 0, 0, 0, 0, 1, 1]);
        for n in [objects.len() as u64, 0, table] {
            out.extend(n.to_be_bytes());
        }
        out
    }

    /// A good plist with `bytes` written over it, that far from its end.
    fn patched(at_from_end: usize, bytes: &[u8]) -> Vec<u8> {
        let mut out = plist(&[b"\xa1\x01", b"\x53abc"]);
        let at = out.len() - at_from_end;
        out[at..at + bytes.len()].copy_from_slice(bytes);
        out
    }

    #[test]
    fn reads_the_first_string_in_every_encoding() {
        let long = [b"\x5f\x11\x01\x00".as_slice(), &[b'x'; 256]].concat();
        for (objects, want) in [
            (vec![b"\xa1\x01".as_slice(), b"\x53abc"], "abc".to_string()),
            (vec![b"\xa2\x02\x01", b"\x53abc", b"\x52de"], "de".into()),
            (vec![b"\xa1\x01", b"\x62\x00\xfc\x65\xe5"], "ü日".into()),
            (vec![b"\xa1\x01", b"\x50"], String::new()),
            (vec![b"\xa1\x01", &long], "x".repeat(256)),
        ] {
            assert_eq!(first_string(&plist(&objects)).as_deref(), Some(&*want));
        }
    }

    #[test]
    fn other_shapes_are_unknown() {
        for objects in [
            vec![b"\xa0\x01".as_slice(), b"\x51a"],   // an empty array
            vec![b"\x51\x01", b"\x51a"],              // no array at all
            vec![b"\xa1\x01", b"\x10\x05"],           // a number first
            vec![b"\xa1\x01", b"\xa1\x02", b"\x51a"], // a nested array first
            vec![b"\xa1\x00"],                        // an array holding itself
            vec![b"\xa1\x07", b"\x51a"],              // a reference past the table
            vec![b"\xa1\x01", b"\x5f\x50\x01a"],      // a count that is no integer
        ] {
            assert_eq!(first_string(&plist(&objects)), None, "{objects:x?}");
        }
        assert_eq!(first_string(b""), None);
        let mut other_version = plist(&[b"\xa1\x01", b"\x51a"]);
        other_version[6] = b'1';
        assert_eq!(first_string(&other_version), None);
        assert_eq!(
            first_string(b"<?xml version=\"1.0\"?><plist><array/></plist>"),
            None
        );
    }

    /// Declared sizes and offsets that overflow or leave the buffer.
    #[test]
    fn hostile_sizes_are_refused_without_panic_or_allocation() {
        let max = u64::MAX.to_be_bytes();
        assert!(first_string(&patched(32, &[])).is_some());
        for bad in [
            patched(8, &max),        // offset table position
            patched(16, &max),       // top object
            patched(26, &[0]),       // offset width
            patched(26, &[9]),       // offset width
            patched(25, &[0]),       // reference width
            patched(25, &[255]),     // reference width
            patched(34, &[255, 11]), // an object's offset
        ] {
            assert_eq!(first_string(&bad), None, "{bad:x?}");
        }
        assert_eq!((uint(&[]), uint(&[0; 9])), (None, None));
        // A top this large overflows index * width as well as table + index.
        let mut bad = patched(16, &max);
        let at = bad.len() - 26;
        bad[at] = 8;
        assert_eq!(first_string(&bad), None);
        for marker in [0x5f, 0x6f, 0xaf] {
            let huge = [&[marker, 0x13][..], &max].concat();
            let objects: [&[u8]; 2] = [b"\xa1\x01", &huge];
            let objects = if marker == 0xaf {
                &objects[1..]
            } else {
                &objects
            };
            assert_eq!(first_string(&plist(objects)), None);
        }
    }

    #[test]
    fn every_truncation_and_byte_change_returns() {
        let good = plist(&[b"\xa2\x01\x02", b"\x53abc", b"\x62\x00\xfc\x65\xe5"]);
        for end in 0..good.len() {
            first_string(&good[..end]);
            for byte in 0..=255 {
                let mut bad = good.clone();
                bad[end] = byte;
                first_string(&bad);
            }
        }
    }
}
