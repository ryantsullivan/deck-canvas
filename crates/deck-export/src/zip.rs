//! A small ZIP writer for OOXML packages. Entries are deflated when that makes them smaller, and
//! carry a fixed date, so the same deck always gives the same bytes.

use std::io::Write;

use flate2::{Compression, write::DeflateEncoder};

/// 1980-01-01, the earliest date ZIP can hold.
const DOS_DATE: u16 = 0x0021;

#[derive(Default)]
pub struct Zip {
    out: Vec<u8>,
    central: Vec<u8>,
    count: u16,
}

fn too_big() -> anyhow::Error {
    anyhow::anyhow!("the file is too large to write as a package (4 GB or 65,535 parts)")
}

impl Zip {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add one entry. Names use `/` and no leading slash.
    pub fn add(&mut self, name: &str, data: &[u8]) -> anyhow::Result<()> {
        let crc = crc32fast::hash(data);
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(data)?;
        let deflated = encoder.finish()?;
        let (method, body): (u16, &[u8]) =
            if deflated.len() < data.len() { (8, &deflated) } else { (0, data) };
        let size = u32::try_from(data.len()).map_err(|_| too_big())?;
        let packed = u32::try_from(body.len()).map_err(|_| too_big())?;
        let offset = u32::try_from(self.out.len()).map_err(|_| too_big())?;
        let name_len = u16::try_from(name.len()).map_err(|_| too_big())?;
        self.count = self.count.checked_add(1).ok_or_else(too_big)?;

        // Shared by the local header and the central directory entry: version needed, flags (names
        // are UTF-8), method, time, date, CRC, sizes, name length, extra length.
        let mut common = Vec::with_capacity(26);
        common.extend_from_slice(&20u16.to_le_bytes());
        common.extend_from_slice(&0x0800u16.to_le_bytes());
        common.extend_from_slice(&method.to_le_bytes());
        common.extend_from_slice(&0u16.to_le_bytes());
        common.extend_from_slice(&DOS_DATE.to_le_bytes());
        common.extend_from_slice(&crc.to_le_bytes());
        common.extend_from_slice(&packed.to_le_bytes());
        common.extend_from_slice(&size.to_le_bytes());
        common.extend_from_slice(&name_len.to_le_bytes());
        common.extend_from_slice(&0u16.to_le_bytes());

        self.out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        self.out.extend_from_slice(&common);
        self.out.extend_from_slice(name.as_bytes());
        self.out.extend_from_slice(body);

        self.central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        self.central.extend_from_slice(&20u16.to_le_bytes()); // made by
        self.central.extend_from_slice(&common);
        self.central.extend_from_slice(&0u16.to_le_bytes()); // comment length
        self.central.extend_from_slice(&0u16.to_le_bytes()); // disk
        self.central.extend_from_slice(&0u16.to_le_bytes()); // internal attributes
        self.central.extend_from_slice(&0u32.to_le_bytes()); // external attributes
        self.central.extend_from_slice(&offset.to_le_bytes());
        self.central.extend_from_slice(name.as_bytes());
        Ok(())
    }

    pub fn finish(mut self) -> anyhow::Result<Vec<u8>> {
        let start = u32::try_from(self.out.len()).map_err(|_| too_big())?;
        let size = u32::try_from(self.central.len()).map_err(|_| too_big())?;
        self.out.append(&mut self.central);
        u32::try_from(self.out.len()).map_err(|_| too_big())?;
        self.out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        self.out.extend_from_slice(&0u16.to_le_bytes());
        self.out.extend_from_slice(&0u16.to_le_bytes());
        self.out.extend_from_slice(&self.count.to_le_bytes());
        self.out.extend_from_slice(&self.count.to_le_bytes());
        self.out.extend_from_slice(&size.to_le_bytes());
        self.out.extend_from_slice(&start.to_le_bytes());
        self.out.extend_from_slice(&0u16.to_le_bytes());
        Ok(self.out)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Read the entries back with only the central directory, as a ZIP reader would.
    pub(crate) fn entries(zip: &[u8]) -> Vec<(String, Vec<u8>)> {
        use std::io::Read;
        let le16 = |at: usize| u16::from_le_bytes([zip[at], zip[at + 1]]) as usize;
        let le32 = |at: usize| u32::from_le_bytes(zip[at..at + 4].try_into().unwrap()) as usize;
        let end = zip.len() - 22;
        assert_eq!(le32(end), 0x0605_4b50);
        let (count, mut at) = (le16(end + 10), le32(end + 16));
        let mut out = Vec::new();
        for _ in 0..count {
            assert_eq!(le32(at), 0x0201_4b50);
            let (method, packed, size) = (le16(at + 10), le32(at + 20), le32(at + 24));
            let (name_len, local) = (le16(at + 28), le32(at + 42));
            let name = String::from_utf8(zip[at + 46..at + 46 + name_len].to_vec()).unwrap();
            let data_at = local + 30 + le16(local + 26) + le16(local + 28);
            let body = &zip[data_at..data_at + packed];
            let data = if method == 8 {
                let mut d = Vec::new();
                flate2::read::DeflateDecoder::new(body).read_to_end(&mut d).unwrap();
                d
            } else {
                body.to_vec()
            };
            assert_eq!(data.len(), size);
            assert_eq!(crc32fast::hash(&data), le32(at + 16) as u32);
            out.push((name, data));
            at += 46 + name_len;
        }
        out
    }

    #[test]
    fn entries_read_back_whole() {
        let mut zip = Zip::new();
        zip.add("a.xml", "<a/>".repeat(100).as_bytes()).unwrap();
        zip.add("dir/b.bin", b"x").unwrap();
        let bytes = zip.finish().unwrap();
        let got = entries(&bytes);
        assert_eq!(got[0], ("a.xml".into(), "<a/>".repeat(100).into_bytes()));
        assert_eq!(got[1], ("dir/b.bin".into(), b"x".to_vec()));
    }
}
