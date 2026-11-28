use serde::Deserialize;
use std::collections::HashMap;
use std::path::Path;

const EMBEDDED_CMUDICT_BIN: &[u8] = include_bytes!("../../../assets/lexicons/cmudict.bin");
const EMBEDDED_TECH_LEXICON: &str = include_str!("../../../assets/lexicons/tech_lexicon.toml");

#[derive(Debug, Deserialize)]
struct TechLexiconFile {
    #[serde(default)]
    entries: HashMap<String, String>,
}

pub struct LexiconStore {
    tech: HashMap<String, String>,
    cmudict: CmuDictView<'static>,
}

impl Default for LexiconStore {
    fn default() -> Self {
        Self::new()
    }
}

impl LexiconStore {
    pub fn new() -> Self {
        let mut tech = HashMap::new();
        if let Ok(parsed) = toml::from_str::<TechLexiconFile>(EMBEDDED_TECH_LEXICON) {
            for (k, v) in parsed.entries {
                tech.insert(k.to_ascii_lowercase(), v);
            }
        }
        let cmudict = CmuDictView::parse(EMBEDDED_CMUDICT_BIN)
            .expect("embedded cmudict.bin must be valid");
        Self { tech, cmudict }
    }

    pub fn reload_user_lexicon(&mut self, path: &Path) -> Result<usize, std::io::Error> {
        let mut merged = HashMap::new();
        if let Ok(parsed) = toml::from_str::<TechLexiconFile>(EMBEDDED_TECH_LEXICON) {
            for (k, v) in parsed.entries {
                merged.insert(k.to_ascii_lowercase(), v);
            }
        }
        let mut user_count = 0;
        if path.exists() {
            let raw = std::fs::read_to_string(path)?;
            if let Ok(parsed) = toml::from_str::<TechLexiconFile>(&raw) {
                user_count = parsed.entries.len();
                for (k, v) in parsed.entries {
                    merged.insert(k.to_ascii_lowercase(), v);
                }
            }
        }
        self.tech = merged;
        Ok(user_count)
    }

    pub fn lookup_tech(&self, word_lower: &str) -> Option<&str> {
        self.tech.get(word_lower).map(String::as_str)
    }

    pub fn lookup_cmudict(&self, word_lower: &str) -> Option<&str> {
        self.cmudict.get(word_lower)
    }
}

struct CmuDictView<'a> {
    count: usize,
    offsets_bytes: &'a [u8],
    data: &'a [u8],
}

impl<'a> CmuDictView<'a> {
    fn parse(bytes: &'a [u8]) -> Option<Self> {
        if bytes.len() < 8 || &bytes[0..4] != b"CMUD" {
            return None;
        }
        let count = u32::from_le_bytes(bytes[4..8].try_into().ok()?) as usize;
        let table_end = 8 + count * 4;
        if bytes.len() < table_end {
            return None;
        }
        Some(Self {
            count,
            offsets_bytes: &bytes[8..table_end],
            data: &bytes[table_end..],
        })
    }

    fn entry_at(&self, idx: usize) -> Option<(&'a str, &'a str)> {
        if idx >= self.count {
            return None;
        }
        let p = idx * 4;
        let off = u32::from_le_bytes(self.offsets_bytes[p..p + 4].try_into().ok()?) as usize;
        if off + 2 > self.data.len() {
            return None;
        }
        let wlen = self.data[off] as usize;
        let ilen = self.data[off + 1] as usize;
        let w_start = off + 2;
        let i_start = w_start + wlen;
        let i_end = i_start + ilen;
        if i_end > self.data.len() {
            return None;
        }
        let w = std::str::from_utf8(&self.data[w_start..i_start]).ok()?;
        let ipa = std::str::from_utf8(&self.data[i_start..i_end]).ok()?;
        Some((w, ipa))
    }

    fn get(&self, word_lower: &str) -> Option<&'a str> {
        let mut lo = 0usize;
        let mut hi = self.count;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let (w, ipa) = self.entry_at(mid)?;
            match w.cmp(word_lower) {
                std::cmp::Ordering::Equal => return Some(ipa),
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
            }
        }
        None
    }
}
