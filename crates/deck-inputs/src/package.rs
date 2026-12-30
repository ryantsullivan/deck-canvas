//! Office files are ZIP packages of XML parts, joined by relationship files. This reads them, with
//! limits on what one file may unpack to.

use std::cell::Cell;
use std::collections::HashMap;
use std::io::Read;

use flate2::read::DeflateDecoder;
use roxmltree::{Document, Node};

/// The most one part, and one whole file, may unpack to.
const MAX_PART: u64 = 64 * 1024 * 1024;
const MAX_ALL: u64 = 256 * 1024 * 1024;

struct Entry {
    method: u16,
    packed: usize,
    local: usize,
}

pub struct Package<'a> {
    bytes: &'a [u8],
    /// By name in small letters: programs differ in how they write the same part's name.
    entries: HashMap<String, Entry>,
    unpacked: Cell<u64>,
}

/// Where a relationship leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rel {
    /// The last word of its type, such as `worksheet`, `chart` or `image`.
    pub kind: String,
    /// The part's name in the package; `None` when it leads outside the file.
    pub part: Option<String>,
}

fn le16(bytes: &[u8], at: usize) -> Option<usize> {
    let b = bytes.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes([b[0], b[1]]).into())
}

fn le32(bytes: &[u8], at: usize) -> Option<usize> {
    let b = bytes.get(at..at.checked_add(4)?)?;
    usize::try_from(u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok()
}

fn entries(bytes: &[u8]) -> Option<HashMap<String, Entry>> {
    // The end record is the last thing in the file, before a comment of 65,535 bytes at most.
    let last = bytes.len().checked_sub(22)?;
    let end = (last.saturating_sub(65_535)..=last)
        .rev()
        .find(|at| bytes[*at..].starts_with(b"PK\x05\x06"))?;
    let (count, mut at) = (le16(bytes, end + 10)?, le32(bytes, end + 16)?);
    let mut out = HashMap::with_capacity(count);
    for _ in 0..count {
        if le32(bytes, at)? != 0x0201_4b50 {
            return None;
        }
        let name_len = le16(bytes, at + 28)?;
        let name = String::from_utf8_lossy(bytes.get(at + 46..at + 46 + name_len)?);
        let entry = Entry {
            method: u16::try_from(le16(bytes, at + 10)?).ok()?,
            packed: le32(bytes, at + 20)?,
            local: le32(bytes, at + 42)?,
        };
        out.insert(name.trim_start_matches('/').to_lowercase(), entry);
        at += 46 + name_len + le16(bytes, at + 30)? + le16(bytes, at + 32)?;
    }
    Some(out)
}

impl<'a> Package<'a> {
    pub fn open(bytes: &'a [u8]) -> Result<Self, String> {
        if bytes.starts_with(b"\xd0\xcf\x11\xe0") {
            return Err("has a password, or is in the format Office used before 2007; open it \
and save it without a password as .docx, .xlsx or .pptx"
                .into());
        }
        let entries = entries(bytes).ok_or("is damaged, or is not an Office file")?;
        Ok(Self { bytes, entries, unpacked: Cell::new(0) })
    }

    /// Names with a space are written with it or with `%20`.
    fn entry(&self, name: &str) -> Option<&Entry> {
        let name = name.to_lowercase();
        self.entries.get(&name).or_else(|| self.entries.get(&name.replace(' ', "%20")))
    }

    /// The names of its parts, in lower case.
    pub fn names(&self) -> Vec<String> {
        self.entries.keys().filter(|name| !name.ends_with('/')).cloned().collect()
    }

    /// Whether the file has a part.
    pub fn has(&self, name: &str) -> bool {
        self.entry(name).is_some()
    }

    /// The bytes of a part, or `None` when the file has no such part.
    pub fn part(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        let Some(entry) = self.entry(name) else { return Ok(None) };
        let damaged = || format!("is damaged: its part `{name}` cannot be read");
        let at = entry.local;
        let body = (|| {
            let start =
                at.checked_add(30)? + le16(self.bytes, at + 26)? + le16(self.bytes, at + 28)?;
            self.bytes.get(start..start.checked_add(entry.packed)?)
        })()
        .ok_or_else(damaged)?;
        let mut out = Vec::new();
        let read = match entry.method {
            0 => body.take(MAX_PART + 1).read_to_end(&mut out),
            8 => DeflateDecoder::new(body).take(MAX_PART + 1).read_to_end(&mut out),
            _ => return Err(damaged()),
        };
        read.map_err(|_| damaged())?;
        let size = out.len() as u64;
        self.unpacked.set(self.unpacked.get() + size);
        if size > MAX_PART || self.unpacked.get() > MAX_ALL {
            return Err(
                "is too large to read here; save the part you need as a smaller file".into()
            );
        }
        Ok(Some(out))
    }

    /// The text of an XML part that has to be there.
    pub fn xml(&self, name: &str) -> Result<String, String> {
        self.xml_if_any(name)?.ok_or_else(|| format!("is damaged: its part `{name}` is missing"))
    }

    pub fn xml_if_any(&self, name: &str) -> Result<Option<String>, String> {
        let Some(bytes) = self.part(name)? else { return Ok(None) };
        let text = crate::text::decode(&bytes);
        text.map(Some).ok_or_else(|| format!("is damaged: its part `{name}` is not text"))
    }

    /// The relationships of a part, by id. The package's own are those of the part ``.
    pub fn rels(&self, part: &str) -> Result<HashMap<String, Rel>, String> {
        let (folder, file) = part.rsplit_once('/').unwrap_or(("", part));
        let slash = if folder.is_empty() { "" } else { "/" };
        let Some(text) = self.xml_if_any(&format!("{folder}{slash}_rels/{file}.rels"))? else {
            return Ok(HashMap::new());
        };
        let doc = parse(&text)?;
        Ok(all(doc.root_element(), "Relationship")
            .filter_map(|r| {
                let kind = r.attribute("Type")?.rsplit('/').next()?.to_string();
                let outside = r.attribute("TargetMode") == Some("External");
                let part = (!outside).then(|| resolve(folder, r.attribute("Target")?)).flatten();
                Some((r.attribute("Id")?.to_string(), Rel { kind, part }))
            })
            .collect())
    }

    /// The main part of the file: the workbook, document or presentation.
    pub fn main_part(&self) -> Result<String, String> {
        let rels = self.rels("")?;
        rels.into_values()
            .find(|r| r.kind == "officeDocument")
            .and_then(|r| r.part)
            .ok_or_else(|| "is not an Office file".into())
    }
}

/// A relationship's target as a part name: relative to `folder`, or from the top after a slash.
fn resolve(folder: &str, target: &str) -> Option<String> {
    let target = target.split('#').next().unwrap_or_default().replace("%20", " ");
    let mut parts: Vec<&str> = match target.starts_with('/') {
        true => Vec::new(),
        false => folder.split('/').filter(|p| !p.is_empty()).collect(),
    };
    for step in target.split('/') {
        match step {
            "" | "." => {}
            ".." => drop(parts.pop()?),
            step => parts.push(step),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// The deepest elements may sit inside each other. The parser goes down a level of the stack for
/// each, and Office itself stays far above this.
const MAX_DEPTH: usize = 256;

/// Whether elements nest deeper than [`MAX_DEPTH`], found without parsing. Text that is not XML may
/// give either answer: the parser refuses it next.
fn too_deep(text: &str) -> bool {
    let mut depth = 0usize;
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        rest = &rest[at..];
        let past = |end: &str| rest.find(end).map_or(rest.len(), |at| at + end.len());
        if rest.starts_with("<!--") {
            rest = &rest[past("-->")..];
        } else if rest.starts_with("<![CDATA[") {
            rest = &rest[past("]]>")..];
        } else if rest.starts_with("<?") {
            rest = &rest[past("?>")..];
        } else {
            // A `>` inside a quoted attribute does not end the tag.
            let mut quote = None;
            let end = rest.bytes().position(|b| match quote {
                Some(q) => {
                    if b == q {
                        quote = None;
                    }
                    false
                }
                None => {
                    if b == b'"' || b == b'\'' {
                        quote = Some(b);
                    }
                    b == b'>'
                }
            });
            let end = end.unwrap_or(rest.len());
            if rest.starts_with("</") {
                depth = depth.saturating_sub(1);
            } else if !rest[..end].ends_with('/') {
                depth += 1;
            }
            if depth > MAX_DEPTH {
                return true;
            }
            rest = &rest[end..];
        }
    }
    false
}

pub fn parse(text: &str) -> Result<Document<'_>, String> {
    if too_deep(text) {
        return Err("is damaged: its parts are nested too deep".into());
    }
    Document::parse(text).map_err(|e| format!("is damaged: {e}"))
}

/// Whether a node is the element `name`. Office writes the same names in two sets of namespaces
/// (transitional and strict), so only the local name is compared.
pub fn is(node: Node, name: &str) -> bool {
    node.is_element() && node.tag_name().name() == name
}

/// The first child element called `name`.
pub fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|n| is(*n, name))
}

/// Every element called `name` under a node, in order.
pub fn all<'a, 'i: 'a>(
    node: Node<'a, 'i>,
    name: &'a str,
) -> impl Iterator<Item = Node<'a, 'i>> + 'a {
    node.descendants().filter(move |n| is(*n, name))
}

/// An attribute by its local name, whichever namespace it is in: `r:id` is `id`.
pub fn attr<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes().find(|a| a.name() == name).map(|a| a.value())
}

/// Whether an XML on/off attribute is on.
pub fn on(value: Option<&str>) -> bool {
    matches!(value, Some("1" | "true" | "on"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_lead_to_parts() {
        assert_eq!(resolve("xl", "worksheets/sheet1.xml").unwrap(), "xl/worksheets/sheet1.xml");
        assert_eq!(resolve("xl/worksheets", "../tables/t1.xml").unwrap(), "xl/tables/t1.xml");
        assert_eq!(resolve("xl", "/xl/a%20b.xml").unwrap(), "xl/a b.xml");
        assert_eq!(resolve("xl", "../../up.xml"), None);
    }

    #[test]
    fn xml_nested_past_any_use_is_refused_before_it_is_parsed() {
        let nested = |n: usize| format!("{}{}", "<a b='>'>".repeat(n), "</a>".repeat(n));
        assert!(parse(&nested(200)).is_ok());
        assert!(parse(&nested(200_000)).unwrap_err().contains("too deep"));
        let flat =
            format!("<r><!-- <a> -->{}<![CDATA[<b>]]></r>", "<a c=\"/\"/><b></b>".repeat(999));
        assert!(parse(&flat).is_ok());
    }

    #[test]
    fn files_that_are_not_packages_say_so() {
        let why = |bytes: &[u8]| Package::open(bytes).err().unwrap();
        assert!(why(b"\xd0\xcf\x11\xe0\xa1\xb1").contains("password"));
        assert!(why(b"hello").contains("not an Office file"));
        assert!(why(&[b'P'; 40]).contains("not an Office file"));

        let mut zip = deck_export::zip::Zip::new();
        zip.add("a.xml", "<a/>".repeat(100).as_bytes()).unwrap();
        let bytes = zip.finish().unwrap();
        assert_eq!(Package::open(&bytes).unwrap().part("A.xml").unwrap().unwrap().len(), 400);
        assert_eq!(Package::open(&bytes).unwrap().part("b.xml"), Ok(None));
        // Cut anywhere, a file is refused rather than read past its end.
        for end in 0..bytes.len() {
            assert!(Package::open(&bytes[..end]).is_err());
        }
        let mut wrong = bytes.clone();
        wrong[34..44].fill(0xff);
        assert!(Package::open(&wrong).unwrap().part("a.xml").is_err());
    }
}
